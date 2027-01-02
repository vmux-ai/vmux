use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::panic::{self, AssertUnwindSafe};
use std::path::Path;
use std::process::Child;
use std::str;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use bevy_ecs::prelude::*;
use image::codecs::jpeg::JpegEncoder;

use super::device::{Axe, Device};
use crate::platform::{
    AcceptedSocket, LoopbackListener, SocketBlocking, SocketNodelay, SocketReadTimeout,
    SocketWriteTimeout,
};
use crate::storage::axe::{AxeProcess, AxeSpawnStreamFn};

#[derive(Component)]
pub(super) struct StreamServer {
    pub port: u16,
    pub capability: String,
    pub(super) layout: BgraFrameLayout,
    stop: Arc<AtomicBool>,
    frames: Option<Arc<EncodedFrameExchange>>,
    pub(super) capture: Option<Arc<Mutex<Option<Child>>>>,
    pub(super) active: AtomicBool,
}

impl TryFrom<(&Axe, Device, Option<(u32, u32)>, Option<String>)> for StreamServer {
    type Error = io::Error;

    fn try_from(
        (axe, device, pixels, allowed_origin): (&Axe, Device, Option<(u32, u32)>, Option<String>),
    ) -> Result<Self, Self::Error> {
        let axe = axe.path.clone();
        let layout = BgraFrameLayout::try_from(pixels.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "simulator pixel size is unavailable",
            )
        })?)?;
        let (listener, port) = LoopbackListener::try_from(())?.0;
        let capability = uuid::Uuid::new_v4().simple().to_string();
        let (stream, capture) = StartCapture::from(layout)(&axe, &device)?;
        let frames = Some(stream.frames.clone());
        let capture = Some(capture);
        let stop = Arc::new(AtomicBool::new(false));
        let listener_stop = stop.clone();
        let listener_capability = capability.clone();
        let listener_thread = thread::Builder::new()
            .name("vmux-simulator-stream".into())
            .spawn(move || {
                AcceptLoop::from(stream)(
                    listener,
                    listener_capability,
                    allowed_origin,
                    listener_stop,
                )
            });
        if let Err(error) = listener_thread {
            stop.store(true, Ordering::Release);
            if let Some(frames) = &frames
                && let Ok(mut state) = frames.state.lock()
            {
                state.closed = true;
                frames.ready.notify_all();
            }
            if let Some(capture) = &capture {
                let () = CaptureProcess(capture).into();
            }
            return Err(error);
        }
        Ok(Self {
            port,
            capability,
            layout,
            stop,
            frames,
            capture,
            active: AtomicBool::new(true),
        })
    }
}

struct CaptureProcess<'a>(&'a Mutex<Option<Child>>);

impl From<CaptureProcess<'_>> for () {
    fn from(capture: CaptureProcess<'_>) {
        let Ok(mut slot) = capture.0.lock() else {
            return;
        };
        let Some(mut child) = slot.take() else {
            return;
        };
        let _ = child.kill();
        let _ = child.wait();
    }
}

type StartCapture =
    Box<dyn FnOnce(&Path, &Device) -> io::Result<(SharedStream, Arc<Mutex<Option<Child>>>)>>;

impl From<BgraFrameLayout> for StartCapture {
    fn from(layout: BgraFrameLayout) -> Self {
        Box::new(move |axe, device| {
            const FRAME_INTERVAL: Duration = Duration::from_millis(67);
            const JPEG_QUALITY: u8 = 90;
            const SCALE: &str = "0.5";
            let (child, mut stdout) = AxeSpawnStreamFn::from(AxeProcess(axe))(&device.udid, SCALE)?;
            let capture = Arc::new(Mutex::new(Some(child)));
            let frames = Arc::new(EncodedFrameExchange::default());
            let published = frames.clone();
            let reader_capture = capture.clone();
            let reader = thread::Builder::new()
                .name("vmux-simulator-capture".into())
                .spawn(move || {
                    let encode = JpegEncode::from(layout);
                    let mut frame = vec![0; layout.frame_bytes];
                    let mut published_at = Instant::now() - FRAME_INTERVAL;
                    loop {
                        if stdout.read_exact(&mut frame).is_err() {
                            break;
                        }
                        let now = Instant::now();
                        if now.duration_since(published_at) < FRAME_INTERVAL {
                            continue;
                        }
                        let Ok(encoded) = encode(&frame, JPEG_QUALITY) else {
                            break;
                        };
                        ReplaceFrame::from(&*published)(encoded);
                        published_at = now;
                    }
                    if let Ok(mut state) = published.state.lock() {
                        state.closed = true;
                        published.ready.notify_all();
                    }
                    let () = CaptureProcess(&reader_capture).into();
                });
            if let Err(error) = reader {
                if let Ok(mut state) = frames.state.lock() {
                    state.closed = true;
                    frames.ready.notify_all();
                }
                let () = CaptureProcess(&capture).into();
                return Err(error);
            }
            Ok((SharedStream { frames }, capture))
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct StreamRequest {
    preflight: bool,
    after: u64,
}

impl TryFrom<(&[u8], &str)> for StreamRequest {
    type Error = io::Error;

    fn try_from((request, capability): (&[u8], &str)) -> Result<Self, Self::Error> {
        let denied = || {
            io::Error::new(
                io::ErrorKind::PermissionDenied,
                "simulator stream capability is missing or invalid",
            )
        };
        let mut lines = str::from_utf8(request).map_err(|_| denied())?.lines();
        let mut parts = lines
            .next()
            .ok_or_else(denied)?
            .trim_end_matches('\r')
            .split_whitespace();
        let (method, target) = (
            parts.next().ok_or_else(denied)?,
            parts.next().ok_or_else(denied)?,
        );
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        if path.strip_prefix('/') != Some(capability) {
            return Err(denied());
        }
        for header in lines.take_while(|line| !line.trim().is_empty()) {
            if let Some((name, value)) = header.split_once(':')
                && name.trim().eq_ignore_ascii_case("host")
            {
                let value = value.trim();
                let host = value
                    .strip_prefix('[')
                    .and_then(|rest| rest.split_once(']').map(|(ip, _)| ip))
                    .unwrap_or_else(|| value.split_once(':').map(|(h, _)| h).unwrap_or(value));
                if !host.eq_ignore_ascii_case("localhost") && host != "127.0.0.1" && host != "::1" {
                    return Err(denied());
                }
            }
        }
        match method {
            "GET" => Ok(Self {
                preflight: false,
                after: query
                    .split('&')
                    .find_map(|field| field.strip_prefix("after=")?.parse().ok())
                    .unwrap_or(0),
            }),
            "OPTIONS" => Ok(Self {
                preflight: true,
                after: 0,
            }),
            _ => Err(denied()),
        }
    }
}

impl TryFrom<(&mut TcpStream, &str)> for StreamRequest {
    type Error = io::Error;

    fn try_from((socket, capability): (&mut TcpStream, &str)) -> Result<Self, Self::Error> {
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut request = Vec::with_capacity(1024);
        let mut chunk = [0; 1024];
        while request.len() < 8192 {
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .filter(|duration| !duration.is_zero())
                .ok_or_else(|| {
                    io::Error::new(io::ErrorKind::TimedOut, "stream request timed out")
                })?;
            let _ = SocketReadTimeout::try_from((&*socket, Some(remaining)))?;
            let count = match socket.read(&mut chunk) {
                Ok(count) => count,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            };
            if count == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "simulator stream request ended early",
                ));
            }
            request.extend_from_slice(&chunk[..count]);
            if request.windows(4).any(|window| window == b"\r\n\r\n") {
                break;
            }
        }
        let _ = SocketReadTimeout::try_from((&*socket, None))?;
        Self::try_from((request.as_slice(), capability))
    }
}

type WriteFrameHeader = Box<dyn Fn(&mut dyn Write, usize, u64, Option<&str>) -> io::Result<()>>;

impl From<StreamRequest> for WriteFrameHeader {
    fn from(_: StreamRequest) -> Self {
        Box::new(|socket, frame_bytes, generation, allowed_origin| {
            let cors = match allowed_origin {
                Some(origin) => format!(
                    "Access-Control-Allow-Origin: {origin}\r\nAccess-Control-Expose-Headers: X-Vmux-Generation\r\n"
                ),
                None => String::new(),
            };
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\n{cors}X-Content-Type-Options: nosniff\r\nCache-Control: no-store\r\nContent-Length: {frame_bytes}\r\nX-Vmux-Generation: {generation}\r\nConnection: close\r\n\r\n"
            )
        })
    }
}

impl Drop for StreamServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(frames) = &self.frames
            && let Ok(mut state) = frames.state.lock()
        {
            state.closed = true;
            frames.ready.notify_all();
        }
        if let Some(capture) = &self.capture {
            let () = CaptureProcess(capture).into();
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct BgraFrameLayout {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) stride: u32,
    frame_bytes: usize,
}

impl TryFrom<(u32, u32)> for BgraFrameLayout {
    type Error = io::Error;

    fn try_from((source_width, source_height): (u32, u32)) -> Result<Self, Self::Error> {
        let invalid = |msg| io::Error::new(io::ErrorKind::InvalidData, msg);
        let width = source_width / 2;
        let height = source_height / 2;
        let row_bytes = width
            .checked_mul(4)
            .ok_or_else(|| invalid("simulator frame width is invalid"))?;
        let stride = row_bytes
            .checked_add(63)
            .map(|value| value & !63)
            .ok_or_else(|| invalid("simulator frame stride is invalid"))?;
        let frame_bytes = stride
            .checked_mul(height)
            .and_then(|value| usize::try_from(value).ok())
            .ok_or_else(|| invalid("simulator frame size is invalid"))?;
        if width == 0 || height == 0 || frame_bytes == 0 {
            return Err(invalid("simulator frame size is empty"));
        }
        Ok(Self {
            width,
            height,
            stride,
            frame_bytes,
        })
    }
}

type JpegEncode = Box<dyn Fn(&[u8], u8) -> io::Result<Vec<u8>>>;

impl From<BgraFrameLayout> for JpegEncode {
    fn from(layout: BgraFrameLayout) -> Self {
        Box::new(move |bgra, quality| {
            let invalid = |msg| io::Error::new(io::ErrorKind::InvalidData, msg);
            if bgra.len() != layout.frame_bytes {
                return Err(invalid("simulator BGRA frame size is invalid"));
            }
            let pixel_count = layout
                .width
                .checked_mul(layout.height)
                .and_then(|value| value.checked_mul(3))
                .and_then(|value| usize::try_from(value).ok())
                .ok_or_else(|| invalid("simulator RGB frame size is invalid"))?;
            let mut rgb = Vec::with_capacity(pixel_count);
            let row_pixels = usize::try_from(layout.width).unwrap_or_default();
            let stride = usize::try_from(layout.stride).unwrap_or_default();
            for row in bgra.chunks_exact(stride) {
                for pixel in row[..row_pixels * 4].chunks_exact(4) {
                    rgb.extend_from_slice(&[pixel[2], pixel[1], pixel[0]]);
                }
            }
            let mut jpeg = Vec::new();
            JpegEncoder::new_with_quality(&mut jpeg, quality)
                .encode(
                    &rgb,
                    layout.width,
                    layout.height,
                    image::ExtendedColorType::Rgb8,
                )
                .map_err(io::Error::other)?;
            Ok(jpeg)
        })
    }
}

#[derive(Clone)]
struct SharedStream {
    frames: Arc<EncodedFrameExchange>,
}

type AcceptLoop = Box<dyn FnOnce(TcpListener, String, Option<String>, Arc<AtomicBool>) + Send>;

impl From<SharedStream> for AcceptLoop {
    fn from(stream: SharedStream) -> Self {
        Box::new(move |listener, capability, allowed_origin, stop| {
            const MAX_PIPE_THREADS: usize = 16;
            const WAIT_TIMEOUT: Duration = Duration::from_secs(15);
            let active_pipes = Arc::new(AtomicUsize::new(0));
            while !stop.load(Ordering::Acquire) {
                let socket = match AcceptedSocket::try_from(&listener) {
                    Ok(AcceptedSocket(Some(socket))) => socket,
                    Ok(AcceptedSocket(None)) => {
                        thread::sleep(Duration::from_millis(25));
                        continue;
                    }
                    Err(error) => {
                        tracing::warn!("simulator stream listener stopped: {error}");
                        return;
                    }
                };
                if let Err(error) = SocketBlocking::try_from(&socket) {
                    tracing::warn!("simulator stream socket could not become blocking: {error}");
                    continue;
                }
                if active_pipes
                    .fetch_update(Ordering::AcqRel, Ordering::Acquire, |count| {
                        (count < MAX_PIPE_THREADS).then_some(count + 1)
                    })
                    .is_err()
                {
                    tracing::warn!("simulator stream pipe limit reached");
                    continue;
                }
                let (stream, capability, allowed_origin, pipes) = (
                    stream.clone(),
                    capability.clone(),
                    allowed_origin.clone(),
                    active_pipes.clone(),
                );
                if thread::Builder::new()
                    .name("vmux-simulator-pipe".into())
                    .spawn(move || {
                        let _ = panic::catch_unwind(AssertUnwindSafe(|| {
                            let mut socket = socket;
                            let Ok(request) =
                                StreamRequest::try_from((&mut socket, capability.as_str()))
                            else {
                                return;
                            };
                            if request.preflight {
                                let _ = SocketWriteTimeout::try_from((
                                    &socket,
                                    Some(Duration::from_secs(2)),
                                ));
                                let cors = match allowed_origin.as_deref() {
                                    Some(origin) => format!(
                                        "Access-Control-Allow-Origin: {origin}\r\nAccess-Control-Allow-Methods: GET, OPTIONS\r\nAccess-Control-Max-Age: 86400\r\n"
                                    ),
                                    None => String::new(),
                                };
                                let _ = write!(
                                    socket,
                                    "HTTP/1.1 204 No Content\r\n{cors}X-Content-Type-Options: nosniff\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                                );
                                return;
                            }
                            let _ = SocketNodelay::from(&socket);
                            let _ = SocketWriteTimeout::try_from((
                                &socket,
                                Some(Duration::from_secs(2)),
                            ));
                            let Some((generation, frame)) =
                                WaitFrame::from(&*stream.frames)(request.after, WAIT_TIMEOUT)
                            else {
                                return;
                            };
                            if WriteFrameHeader::from(request)(
                                &mut socket,
                                frame.len(),
                                generation,
                                allowed_origin.as_deref(),
                            )
                            .is_err()
                            {
                                return;
                            }
                            if let Err(error) = socket.write_all(&frame) {
                                tracing::warn!("simulator frame write failed: {error}");
                            }
                        }));
                        pipes.fetch_sub(1, Ordering::AcqRel);
                    })
                    .is_err()
                {
                    active_pipes.fetch_sub(1, Ordering::AcqRel);
                    tracing::warn!("could not spawn a stream thread");
                }
            }
        })
    }
}

#[derive(Default)]
struct EncodedFrameExchange {
    state: Mutex<EncodedFrameState>,
    ready: Condvar,
}

type ReplaceFrame<'a> = Box<dyn FnOnce(Vec<u8>) + 'a>;

impl<'a> From<&'a EncodedFrameExchange> for ReplaceFrame<'a> {
    fn from(exchange: &'a EncodedFrameExchange) -> Self {
        Box::new(move |frame| {
            let Ok(mut state) = exchange.state.lock() else {
                return;
            };
            if state.closed {
                return;
            }
            state.latest = Some(Arc::from(frame));
            state.generation = state.generation.wrapping_add(1).max(1);
            exchange.ready.notify_all();
        })
    }
}

type WaitFrame<'a> = Box<dyn FnOnce(u64, Duration) -> Option<(u64, Arc<[u8]>)> + 'a>;

impl<'a> From<&'a EncodedFrameExchange> for WaitFrame<'a> {
    fn from(exchange: &'a EncodedFrameExchange) -> Self {
        Box::new(move |generation, timeout| {
            let mut state = exchange.state.lock().ok()?;
            let deadline = Instant::now() + timeout;
            while state.generation == generation && !state.closed {
                let remaining = deadline.checked_duration_since(Instant::now())?;
                let (next, result) = exchange.ready.wait_timeout(state, remaining).ok()?;
                state = next;
                if result.timed_out() {
                    break;
                }
            }
            if state.closed || state.generation == generation {
                return None;
            }
            Some((state.generation, state.latest.as_ref()?.clone()))
        })
    }
}

#[derive(Default)]
struct EncodedFrameState {
    latest: Option<Arc<[u8]>>,
    generation: u64,
    closed: bool,
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::process::Command;

    use bevy_ecs::system::RunSystemOnce;

    use super::*;

    #[test]
    fn bgra_layout_matches_core_video_stride_alignment() {
        let layout = BgraFrameLayout::try_from((1206, 2622)).unwrap();

        assert_eq!(layout.width, 603);
        assert_eq!(layout.height, 1311);
        assert_eq!(layout.stride, 2432);
        assert_eq!(layout.frame_bytes, 3_188_352);
    }

    #[test]
    fn bgra_frames_encode_as_bounded_jpeg_images() {
        let layout = BgraFrameLayout::try_from((120, 240)).unwrap();
        let mut bgra = vec![0; layout.frame_bytes];
        for pixel in bgra.chunks_exact_mut(4) {
            pixel.copy_from_slice(&[30, 20, 10, 255]);
        }

        let jpeg = JpegEncode::from(layout)(&bgra, 75).unwrap();
        let decoded = image::load_from_memory_with_format(&jpeg, image::ImageFormat::Jpeg).unwrap();

        assert_eq!(decoded.width(), layout.width);
        assert_eq!(decoded.height(), layout.height);
        assert!(jpeg.len() < layout.frame_bytes);
    }

    #[test]
    fn stream_requests_require_the_capability() {
        assert!(
            StreamRequest::try_from((
                b"GET /secret HTTP/1.1\r\nHost: localhost\r\n\r\n".as_slice(),
                "secret"
            ))
            .is_ok()
        );
        assert!(
            StreamRequest::try_from((
                b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n".as_slice(),
                "secret"
            ))
            .is_err()
        );
        assert!(
            StreamRequest::try_from((
                b"GET /secret-extra HTTP/1.1\r\nHost: localhost\r\n\r\n".as_slice(),
                "secret"
            ))
            .is_err()
        );
        assert!(
            StreamRequest::try_from((
                b"GET /secret HTTP/1.1\r\nHost: evil.example:8080\r\n\r\n".as_slice(),
                "secret"
            ))
            .is_err()
        );
        assert_eq!(
            StreamRequest::try_from((
                b"OPTIONS /secret HTTP/1.1\r\nHost: 127.0.0.1:8080\r\n\r\n".as_slice(),
                "secret"
            ))
            .ok(),
            Some(StreamRequest {
                preflight: true,
                after: 0,
            })
        );
    }

    #[test]
    fn encoded_frames_are_shared_between_stream_clients() {
        let frames = EncodedFrameExchange::default();
        ReplaceFrame::from(&frames)(vec![1, 2, 3]);

        let (_, first) =
            WaitFrame::from(&frames)(0, Duration::from_secs(15)).expect("first client");
        let (_, second) =
            WaitFrame::from(&frames)(0, Duration::from_secs(15)).expect("second client");

        assert!(Arc::ptr_eq(&first, &second));
    }

    #[test]
    fn a_frame_response_is_bounded_so_webviews_do_not_buffer_forever() {
        let mut response = Vec::new();
        WriteFrameHeader::from(StreamRequest {
            preflight: false,
            after: 0,
        })(&mut response, 3, 7, Some("vmux://simulator"))
        .unwrap();

        let response = String::from_utf8(response).unwrap();
        assert!(response.contains("Content-Length: 3\r\n"));
        assert!(response.contains("X-Vmux-Generation: 7\r\n"));
        assert!(response.contains("Access-Control-Allow-Origin: vmux://simulator\r\n"));
        assert!(response.contains("X-Content-Type-Options: nosniff\r\n"));
        assert!(!response.contains("Access-Control-Allow-Origin: *"));
        assert!(!response.contains("Access-Control-Allow-Private-Network"));
        assert!(!response.contains("Transfer-Encoding"));

        let mut headless = Vec::new();
        WriteFrameHeader::from(StreamRequest {
            preflight: false,
            after: 0,
        })(&mut headless, 3, 7, None)
        .unwrap();
        let headless = String::from_utf8(headless).unwrap();
        assert!(!headless.contains("Access-Control-Allow-Origin"));
    }

    #[test]
    fn a_frame_request_carries_the_generation_it_has_already_drawn() {
        assert_eq!(
            StreamRequest::try_from((
                b"GET /secret?after=42 HTTP/1.1\r\n\r\n".as_slice(),
                "secret"
            ))
            .ok(),
            Some(StreamRequest {
                preflight: false,
                after: 42,
            })
        );
    }

    #[test]
    fn waiting_for_a_next_frame_times_out_when_stream_is_idle() {
        let frames = EncodedFrameExchange::default();
        ReplaceFrame::from(&frames)(vec![1, 2, 3]);
        let (generation, _) = WaitFrame::from(&frames)(0, Duration::from_millis(50)).unwrap();

        let started = Instant::now();
        assert!(WaitFrame::from(&frames)(generation, Duration::from_millis(25)).is_none());
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn stop_capture_clears_reaped_child_before_set_active_can_signal() {
        let child = Command::new("/bin/sh")
            .args(["-c", "exit 0"])
            .spawn()
            .unwrap();
        let capture = Arc::new(Mutex::new(Some(child)));
        let () = CaptureProcess(&capture).into();
        assert!(capture.lock().unwrap().is_none());

        let mut world = World::new();
        let entity = world
            .spawn(StreamServer {
                port: 0,
                capability: String::new(),
                layout: BgraFrameLayout::try_from((120, 240)).unwrap(),
                stop: Arc::new(AtomicBool::new(true)),
                frames: None,
                capture: Some(capture.clone()),
                active: AtomicBool::new(true),
            })
            .id();
        RunSystemOnce::run_system_once(&mut world, super::super::sync_stream_activity).unwrap();
        world
            .entity_mut(entity)
            .insert(vmux_ecs::Selected::<crate::SimulatorPlugin>::default());
        RunSystemOnce::run_system_once(&mut world, super::super::sync_stream_activity).unwrap();
        assert!(capture.lock().unwrap().is_none());
    }

    #[test]
    fn start_returns_error_when_capture_process_cannot_spawn() {
        let axe = Axe {
            path: PathBuf::from("/nonexistent/vmux-axe-binary"),
        };
        let device = Device {
            udid: "00000000-0000-0000-0000-000000000000".into(),
            name: "Test".into(),
            version: None,
        };
        assert!(StreamServer::try_from((&axe, device, Some((120, 240)), None)).is_err());
    }
}
