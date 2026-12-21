use super::device::{Axe, SimulatorDevice};
use crate::driver::stream::StreamSocketDriver;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, ChildStdout, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

#[derive(Component)]
pub struct StreamServer {
    pub port: u16,
    pub capability: String,
    pub(super) layout: BgraFrameLayout,
    stop: Arc<AtomicBool>,
    frames: Option<Arc<EncodedFrameExchange>>,
    capture: Option<Arc<Mutex<Option<Child>>>>,
    active: AtomicBool,
}

impl StreamServer {
    pub fn start(
        axe: &Axe,
        device: SimulatorDevice,
        pixels: Option<(u32, u32)>,
    ) -> io::Result<Self> {
        let axe = axe.path.clone();
        let layout = BgraFrameLayout::try_from(pixels.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "simulator pixel size is unavailable",
            )
        })?)?;
        let (listener, port) = StreamSocketDriver::bind_loopback()?;
        let capability = uuid::Uuid::new_v4().simple().to_string();
        let (stream, capture) = CaptureProcess::start(&axe, &device, layout)?;
        let frames = Some(stream.frames.clone());
        let capture = Some(capture);
        let stop = Arc::new(AtomicBool::new(false));
        let listener_stop = stop.clone();
        let listener_capability = capability.clone();
        let listener_thread = std::thread::Builder::new()
            .name("vmux-simulator-stream".into())
            .spawn(move || {
                SharedStream::accept_loop(listener, stream, listener_capability, listener_stop)
            });
        if let Err(error) = listener_thread {
            stop.store(true, Ordering::Release);
            if let Some(frames) = &frames {
                frames.close();
            }
            if let Some(capture) = &capture {
                CaptureProcess(capture).stop();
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

#[derive(SystemParam)]
pub(super) struct StreamControl<'w, 's> {
    streams: Query<'w, 's, &'static StreamServer>,
}

impl StreamControl<'_, '_> {
    pub(super) fn set_active(&self, entity: Entity, active: bool) {
        let Ok(stream) = self.streams.get(entity) else {
            return;
        };
        if stream.active.swap(active, Ordering::AcqRel) == active {
            return;
        }
        let Some(mut slot) = stream.capture.as_ref().and_then(|c| c.lock().ok()) else {
            return;
        };
        let Some(child) = slot.as_mut() else {
            return;
        };
        if matches!(child.try_wait(), Ok(Some(_))) {
            *slot = None;
            return;
        }
        if let Ok(pid) = i32::try_from(child.id()) {
            let signal = if active { libc::SIGCONT } else { libc::SIGSTOP };
            unsafe { libc::kill(pid, signal) };
        }
    }
}

struct CaptureProcess<'a>(&'a Mutex<Option<Child>>);

impl CaptureProcess<'_> {
    const FRAME_INTERVAL: Duration = Duration::from_millis(67);
    const JPEG_QUALITY: u8 = 90;
    const SCALE: &'static str = "0.5";

    fn start(
        axe: &PathBuf,
        device: &SimulatorDevice,
        layout: BgraFrameLayout,
    ) -> io::Result<(SharedStream, Arc<Mutex<Option<Child>>>)> {
        let (child, stdout) = Self::spawn_bgra(axe, device)?;
        let capture = Arc::new(Mutex::new(Some(child)));
        let frames = Arc::new(EncodedFrameExchange::default());
        let published = frames.clone();
        let reader_capture = capture.clone();
        let reader = std::thread::Builder::new()
            .name("vmux-simulator-capture".into())
            .spawn(move || {
                Self::read_bgra(stdout, published, layout, Self::FRAME_INTERVAL);
                CaptureProcess(&reader_capture).stop();
            });
        if let Err(error) = reader {
            frames.close();
            CaptureProcess(&capture).stop();
            return Err(error);
        }
        Ok((SharedStream { frames }, capture))
    }

    fn spawn_bgra(axe: &PathBuf, device: &SimulatorDevice) -> io::Result<(Child, ChildStdout)> {
        let mut child = std::process::Command::new(axe)
            .args(["stream-video", "--udid", &device.udid])
            .args(["--format", "bgra"])
            .args(["--scale", Self::SCALE])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let stdout = child.stdout.take().ok_or_else(|| {
            io::Error::other("simulator capture process did not provide a stdout pipe")
        })?;
        Ok((child, stdout))
    }

    fn read_bgra(
        mut stdout: ChildStdout,
        frames: Arc<EncodedFrameExchange>,
        layout: BgraFrameLayout,
        interval: Duration,
    ) {
        let mut frame = vec![0; layout.frame_bytes];
        let mut published_at = Instant::now() - interval;
        loop {
            if stdout.read_exact(&mut frame).is_err() {
                frames.close();
                return;
            }
            let now = Instant::now();
            if now.duration_since(published_at) < interval {
                continue;
            }
            let Ok(encoded) = layout.jpeg(&frame, Self::JPEG_QUALITY) else {
                frames.close();
                return;
            };
            frames.replace(encoded);
            published_at = now;
        }
    }

    fn stop(&self) {
        let Ok(mut slot) = self.0.lock() else {
            return;
        };
        let Some(mut child) = slot.take() else {
            return;
        };
        let _ = child.kill();
        let _ = child.wait();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct StreamRequest {
    preflight: bool,
    after: u64,
}

impl StreamRequest {
    fn read(socket: &mut TcpStream, capability: &str) -> io::Result<Self> {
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
            StreamSocketDriver::set_read_timeout(socket, Some(remaining))?;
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
        StreamSocketDriver::set_read_timeout(socket, None)?;
        Self::parse(&request, capability).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::PermissionDenied,
                "simulator stream capability is missing or invalid",
            )
        })
    }

    fn parse(request: &[u8], capability: &str) -> Option<Self> {
        let mut lines = std::str::from_utf8(request).ok()?.lines();
        let mut parts = lines.next()?.trim_end_matches('\r').split_whitespace();
        let (method, target) = (parts.next()?, parts.next()?);
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        if path.strip_prefix('/') != Some(capability) {
            return None;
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
                    return None;
                }
            }
        }
        match method {
            "GET" => Some(Self {
                preflight: false,
                after: query
                    .split('&')
                    .find_map(|field| field.strip_prefix("after=")?.parse().ok())
                    .unwrap_or(0),
            }),
            "OPTIONS" => Some(Self {
                preflight: true,
                after: 0,
            }),
            _ => None,
        }
    }

    fn write_preflight(socket: &mut TcpStream) -> io::Result<()> {
        socket.write_all(
            b"HTTP/1.1 204 No Content\r\nAccess-Control-Allow-Origin: vmux://simulator\r\nAccess-Control-Allow-Methods: GET, OPTIONS\r\nAccess-Control-Max-Age: 86400\r\nX-Content-Type-Options: nosniff\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        )
    }

    fn write_header(
        socket: &mut impl Write,
        frame_bytes: usize,
        generation: u64,
    ) -> io::Result<()> {
        write!(
            socket,
            "HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\nAccess-Control-Allow-Origin: vmux://simulator\r\nAccess-Control-Expose-Headers: X-Vmux-Generation\r\nX-Content-Type-Options: nosniff\r\nCache-Control: no-store\r\nContent-Length: {frame_bytes}\r\nX-Vmux-Generation: {generation}\r\nConnection: close\r\n\r\n"
        )
    }
}

impl Drop for StreamServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(frames) = &self.frames {
            frames.close();
        }
        if let Some(capture) = &self.capture {
            CaptureProcess(capture).stop();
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
        let width = source_width / 2;
        let height = source_height / 2;
        let row_bytes = width.checked_mul(4).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "simulator frame width is invalid",
            )
        })?;
        let stride = row_bytes
            .checked_add(63)
            .map(|value| value & !63)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "simulator frame stride is invalid",
                )
            })?;
        let frame_bytes = stride
            .checked_mul(height)
            .and_then(|value| usize::try_from(value).ok())
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "simulator frame size is invalid",
                )
            })?;
        if width == 0 || height == 0 || frame_bytes == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "simulator frame size is empty",
            ));
        }
        Ok(Self {
            width,
            height,
            stride,
            frame_bytes,
        })
    }
}

impl BgraFrameLayout {
    fn jpeg(self, bgra: &[u8], quality: u8) -> io::Result<Vec<u8>> {
        if bgra.len() != self.frame_bytes {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "simulator BGRA frame size is invalid",
            ));
        }
        let pixel_count = self
            .width
            .checked_mul(self.height)
            .and_then(|value| value.checked_mul(3))
            .and_then(|value| usize::try_from(value).ok())
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "simulator RGB frame size is invalid",
                )
            })?;
        let mut rgb = Vec::with_capacity(pixel_count);
        let row_pixels = usize::try_from(self.width).unwrap_or_default();
        let stride = usize::try_from(self.stride).unwrap_or_default();
        for row in bgra.chunks_exact(stride) {
            for pixel in row[..row_pixels * 4].chunks_exact(4) {
                rgb.extend_from_slice(&[pixel[2], pixel[1], pixel[0]]);
            }
        }
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, quality)
            .encode(
                &rgb,
                self.width,
                self.height,
                image::ExtendedColorType::Rgb8,
            )
            .map_err(io::Error::other)?;
        Ok(jpeg)
    }
}

#[derive(Clone)]
struct SharedStream {
    frames: Arc<EncodedFrameExchange>,
}

impl SharedStream {
    const MAX_PIPE_THREADS: usize = 16;

    fn claim_pipe(active: &AtomicUsize, max: usize) -> bool {
        active
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |count| {
                (count < max).then_some(count + 1)
            })
            .is_ok()
    }

    fn accept_loop(
        listener: TcpListener,
        stream: SharedStream,
        capability: String,
        stop: Arc<AtomicBool>,
    ) {
        let active_pipes = Arc::new(AtomicUsize::new(0));
        while !stop.load(Ordering::Acquire) {
            let socket = match StreamSocketDriver::accept(&listener) {
                Ok(Some(socket)) => socket,
                Ok(None) => {
                    std::thread::sleep(Duration::from_millis(25));
                    continue;
                }
                Err(error) => {
                    tracing::warn!("simulator stream listener stopped: {error}");
                    return;
                }
            };
            if let Err(error) = StreamSocketDriver::set_blocking(&socket) {
                tracing::warn!("simulator stream socket could not become blocking: {error}");
                continue;
            }
            if !Self::claim_pipe(&active_pipes, Self::MAX_PIPE_THREADS) {
                tracing::warn!("simulator stream pipe limit reached");
                continue;
            }
            let (stream, capability, pipes) =
                (stream.clone(), capability.clone(), active_pipes.clone());
            if std::thread::Builder::new()
                .name("vmux-simulator-pipe".into())
                .spawn(move || {
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        Self::pipe(socket, stream, &capability);
                    }));
                    pipes.fetch_sub(1, Ordering::AcqRel);
                })
                .is_err()
            {
                active_pipes.fetch_sub(1, Ordering::AcqRel);
                tracing::warn!("could not spawn a stream thread");
            }
        }
    }

    fn pipe(mut socket: TcpStream, stream: SharedStream, capability: &str) {
        let Ok(request) = StreamRequest::read(&mut socket, capability) else {
            return;
        };
        if request.preflight {
            let _ = StreamSocketDriver::set_write_timeout(&socket, Some(Duration::from_secs(2)));
            let _ = StreamRequest::write_preflight(&mut socket);
            return;
        }
        Self::write_bgra(socket, stream, request.after);
    }

    fn write_bgra(mut socket: TcpStream, stream: SharedStream, after: u64) {
        StreamSocketDriver::set_nodelay(&socket);
        let _ = StreamSocketDriver::set_write_timeout(&socket, Some(Duration::from_secs(2)));
        let Some((generation, frame)) = stream.frames.after(after) else {
            return;
        };
        if StreamRequest::write_header(&mut socket, frame.len(), generation).is_err() {
            return;
        }
        if let Err(error) = socket.write_all(&frame) {
            tracing::warn!("simulator frame write failed: {error}");
        }
    }
}

#[derive(Default)]
struct EncodedFrameExchange {
    state: Mutex<EncodedFrameState>,
    ready: Condvar,
}

impl EncodedFrameExchange {
    const WAIT_TIMEOUT: Duration = Duration::from_secs(15);

    fn replace(&self, frame: Vec<u8>) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        if state.closed {
            return;
        }
        state.latest = Some(Arc::from(frame));
        state.generation = state.generation.wrapping_add(1).max(1);
        self.ready.notify_all();
    }

    fn after(&self, generation: u64) -> Option<(u64, Arc<[u8]>)> {
        self.after_timeout(generation, Self::WAIT_TIMEOUT)
    }

    fn after_timeout(&self, generation: u64, timeout: Duration) -> Option<(u64, Arc<[u8]>)> {
        let mut state = self.state.lock().ok()?;
        let deadline = Instant::now() + timeout;
        while state.generation == generation && !state.closed {
            let remaining = deadline.checked_duration_since(Instant::now())?;
            let (next, result) = self.ready.wait_timeout(state, remaining).ok()?;
            state = next;
            if result.timed_out() {
                break;
            }
        }
        if state.closed || state.generation == generation {
            return None;
        }
        Some((state.generation, state.latest.as_ref()?.clone()))
    }

    fn close(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.closed = true;
            self.ready.notify_all();
        }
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

        let jpeg = layout.jpeg(&bgra, 75).unwrap();
        let decoded = image::load_from_memory_with_format(&jpeg, image::ImageFormat::Jpeg).unwrap();

        assert_eq!(decoded.width(), layout.width);
        assert_eq!(decoded.height(), layout.height);
        assert!(jpeg.len() < layout.frame_bytes);
    }

    #[test]
    fn stream_requests_require_the_capability() {
        assert!(
            StreamRequest::parse(b"GET /secret HTTP/1.1\r\nHost: localhost\r\n\r\n", "secret")
                .is_some()
        );
        assert!(
            StreamRequest::parse(b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n", "secret").is_none()
        );
        assert!(
            StreamRequest::parse(
                b"GET /secret-extra HTTP/1.1\r\nHost: localhost\r\n\r\n",
                "secret"
            )
            .is_none()
        );
        assert!(
            StreamRequest::parse(
                b"GET /secret HTTP/1.1\r\nHost: evil.example:8080\r\n\r\n",
                "secret"
            )
            .is_none()
        );
        assert_eq!(
            StreamRequest::parse(
                b"OPTIONS /secret HTTP/1.1\r\nHost: 127.0.0.1:8080\r\n\r\n",
                "secret"
            ),
            Some(StreamRequest {
                preflight: true,
                after: 0,
            })
        );
    }

    #[test]
    fn encoded_frames_are_shared_between_stream_clients() {
        let frames = EncodedFrameExchange::default();
        frames.replace(vec![1, 2, 3]);

        let (_, first) = frames.after(0).expect("first client");
        let (_, second) = frames.after(0).expect("second client");

        assert!(Arc::ptr_eq(&first, &second));
    }

    #[test]
    fn a_frame_response_is_bounded_so_webviews_do_not_buffer_forever() {
        let mut response = Vec::new();
        StreamRequest::write_header(&mut response, 3, 7).unwrap();

        let response = String::from_utf8(response).unwrap();
        assert!(response.contains("Content-Length: 3\r\n"));
        assert!(response.contains("X-Vmux-Generation: 7\r\n"));
        assert!(response.contains("Access-Control-Allow-Origin: vmux://simulator\r\n"));
        assert!(response.contains("X-Content-Type-Options: nosniff\r\n"));
        assert!(!response.contains("Access-Control-Allow-Origin: *"));
        assert!(!response.contains("Access-Control-Allow-Private-Network"));
        assert!(!response.contains("Transfer-Encoding"));
    }

    #[test]
    fn a_frame_request_carries_the_generation_it_has_already_drawn() {
        assert_eq!(
            StreamRequest::parse(b"GET /secret?after=42 HTTP/1.1\r\n\r\n", "secret"),
            Some(StreamRequest {
                preflight: false,
                after: 42,
            })
        );
    }

    #[test]
    fn waiting_for_a_next_frame_times_out_when_stream_is_idle() {
        let frames = EncodedFrameExchange::default();
        frames.replace(vec![1, 2, 3]);
        let (generation, _) = frames.after_timeout(0, Duration::from_millis(50)).unwrap();

        let started = Instant::now();
        assert!(
            frames
                .after_timeout(generation, Duration::from_millis(25))
                .is_none()
        );
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn stop_capture_clears_reaped_child_before_set_active_can_signal() {
        let child = std::process::Command::new("/bin/sh")
            .args(["-c", "exit 0"])
            .spawn()
            .unwrap();
        let capture = Arc::new(Mutex::new(Some(child)));
        CaptureProcess(&capture).stop();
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
        let mut state = bevy_ecs::system::SystemState::<StreamControl>::new(&mut world);
        let control = state.get(&world).unwrap();
        control.set_active(entity, false);
        control.set_active(entity, true);
        assert!(capture.lock().unwrap().is_none());
    }

    #[test]
    fn start_returns_error_when_capture_process_cannot_spawn() {
        let axe = Axe {
            path: PathBuf::from("/nonexistent/vmux-axe-binary"),
        };
        let device = SimulatorDevice {
            udid: "00000000-0000-0000-0000-000000000000".into(),
            name: "Test".into(),
            version: None,
        };
        assert!(StreamServer::start(&axe, device, Some((120, 240))).is_err());
    }
}
