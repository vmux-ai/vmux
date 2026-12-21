use std::sync::{Arc, Mutex, Weak};
use std::time::Instant;

use bevy_ecs::prelude::Entity;
use bevy_tasks::{IoTaskPool, Task, TaskPool, futures_lite::future};
use bevy_winit::WINIT_WINDOWS;
use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchRetained};
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AllocAnyThread, DefinedClass, define_class, msg_send};
use objc2_app_kit::NSView;
use objc2_av_foundation::AVAssetWriterStatus;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_media::{CMSampleBuffer, CMTime};
use objc2_foundation::{NSError, NSOperatingSystemVersion, NSProcessInfo};
use objc2_screen_capture_kit::{
    SCContentFilter, SCShareableContent, SCStream, SCStreamConfiguration, SCStreamOutput,
    SCStreamOutputType,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::driver::recording_encode::{EncodeState, GifEncoder, GifMsg, SendCell};
use crate::recording::lifecycle::Source;
use crate::recording::ports::{
    CaptureControl, CaptureHandle, Completion, Encoded, OpenCapture, OpenRequest, Opened,
};

const PIXEL_FORMAT_BGRA: u32 = 0x4247_5241;
const PERMISSION_MSG: &str = "Screen Recording permission required - grant it in System Settings > Privacy & Security > Screen Recording, then call record_start again.";

unsafe extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
}

struct RecordingState {
    stream: Mutex<Option<SendCell<Retained<SCStream>>>>,
    encode: Mutex<EncodeState>,
    gif_join: Mutex<Option<Task<Result<(), String>>>>,
    _queue: SendCell<DispatchRetained<DispatchQueue>>,
    _delegate: Mutex<Option<SendCell<Retained<StreamOutput>>>>,
    attempt: Entity,
    completion: Completion,
    finalizing: Mutex<bool>,
}

pub(crate) struct Backend;

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "VmuxCaptureStreamOutput"]
    #[ivars = (vmux_ecs::EntityTarget<Source>, Weak<RecordingState>)]
    struct StreamOutput;

    unsafe impl NSObjectProtocol for StreamOutput {}

    unsafe impl SCStreamOutput for StreamOutput {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        fn did_output(
            &self,
            _stream: &SCStream,
            sample: &CMSampleBuffer,
            kind: SCStreamOutputType,
        ) {
            if kind != SCStreamOutputType::Screen {
                return;
            }
            let (owner, state) = self.ivars();
            let Some(state) = state.upgrade() else {
                return;
            };
            if vmux_ecs::EntityTargetOps(*owner).entity() != state.attempt {
                return;
            }
            state.handle_sample(sample);
        }
    }
);

impl RecordingState {
    fn handle_sample(&self, sample: &CMSampleBuffer) {
        crate::driver::recording_encode::RecordingEncoder::append_sample(
            &mut self.encode.lock().unwrap(),
            sample,
        );
    }

    fn prepare(request: &OpenRequest, completion: Completion) -> Result<Arc<Self>, String> {
        let (gif_tx, gif_rx) = match &request.temp_gif {
            Some(_) => {
                let (tx, rx) = crossbeam_channel::bounded::<GifMsg>(8);
                (Some(tx), Some(rx))
            }
            None => (None, None),
        };
        let encode = EncodeState::new(
            &request.temp_mp4,
            request.width,
            request.height,
            request.bitrate,
            Instant::now(),
            gif_tx,
            request.gif_fps,
            request.gif_max_edge,
        )?;
        let gif_join = match (request.temp_gif.clone(), gif_rx) {
            (Some(path), Some(rx)) => {
                let fps = request.gif_fps;
                Some(
                    IoTaskPool::get_or_init(TaskPool::new)
                        .spawn(async move { GifEncoder::run(path, rx, fps) }),
                )
            }
            _ => None,
        };
        Ok(Arc::new(Self {
            stream: Mutex::new(None),
            encode: Mutex::new(encode),
            gif_join: Mutex::new(gif_join),
            _queue: SendCell(DispatchQueue::new("ai.vmux.recording", None)),
            _delegate: Mutex::new(None),
            attempt: request.attempt,
            completion,
            finalizing: Mutex::new(false),
        }))
    }

    fn attach(self: Arc<Self>, filter: &SCContentFilter, configuration: &SCStreamConfiguration) {
        let delegate = StreamOutput::alloc().set_ivars((
            vmux_ecs::EntityTarget::new(self.attempt),
            Arc::downgrade(&self),
        ));
        let delegate: Retained<StreamOutput> = unsafe { msg_send![super(delegate), init] };
        let stream = unsafe {
            SCStream::initWithFilter_configuration_delegate(
                SCStream::alloc(),
                filter,
                configuration,
                None,
            )
        };
        if let Err(error) = unsafe {
            stream.addStreamOutput_type_sampleHandlerQueue_error(
                ProtocolObject::from_ref(&*delegate),
                SCStreamOutputType::Screen,
                Some(&self._queue.0),
            )
        } {
            self.completion.opened(Opened {
                attempt: self.attempt,
                handle: Some(CaptureHandle::new(self.clone())),
                result: Err(format!("addStreamOutput failed: {error:?}")),
            });
            return;
        }
        *self.stream.lock().unwrap() = Some(SendCell(stream.clone()));
        *self._delegate.lock().unwrap() = Some(SendCell(delegate));
        let state = self.clone();
        let start_block = RcBlock::new(move |error: *mut NSError| {
            let result = if error.is_null() {
                Ok(state.encode.lock().unwrap().start)
            } else {
                let description = unsafe { (*error).localizedDescription() };
                Err(format!("startCapture failed: {description}"))
            };
            state.completion.opened(Opened {
                attempt: state.attempt,
                handle: Some(CaptureHandle::new(state.clone())),
                result,
            });
        });
        unsafe { stream.startCaptureWithCompletionHandler(Some(&start_block)) };
    }

    fn finish_writer(self: Arc<Self>, stream_error: Option<String>) {
        let (appended, writer) = {
            let mut encode = self.encode.lock().unwrap();
            encode.finished = true;
            encode.gif_tx = None;
            if encode.appended > 0
                && unsafe { encode.writer.0.status() } == AVAssetWriterStatus::Writing
            {
                unsafe { encode.input.0.markAsFinished() };
            }
            (encode.appended, encode.writer.0.clone())
        };
        let gif_error = self
            .gif_join
            .lock()
            .unwrap()
            .take()
            .and_then(|task| future::block_on(task).err());
        if appended == 0 {
            unsafe { writer.cancelWriting() };
            self.deliver(Err(
                "recording captured no frames (grant Screen Recording permission and retry)".into(),
            ));
            return;
        }
        if unsafe { writer.status() } != AVAssetWriterStatus::Writing {
            let result = match stream_error.or(gif_error) {
                Some(error) => Err(error),
                None if unsafe { writer.status() } == AVAssetWriterStatus::Completed => Ok(()),
                None => {
                    let error = unsafe { writer.error() };
                    Err(match error {
                        Some(error) => {
                            format!("recording writer failed: {}", error.localizedDescription())
                        }
                        None => "recording writer did not complete".into(),
                    })
                }
            };
            self.deliver(result);
            return;
        }
        let state = self.clone();
        let observed_writer = writer.clone();
        let completion = RcBlock::new(move || {
            let result = match stream_error.as_ref().or(gif_error.as_ref()) {
                Some(error) => Err(error.clone()),
                None if unsafe { observed_writer.status() } == AVAssetWriterStatus::Completed => {
                    Ok(())
                }
                None => {
                    let error = unsafe { observed_writer.error() };
                    Err(match error {
                        Some(error) => {
                            format!("recording writer failed: {}", error.localizedDescription())
                        }
                        None => "recording writer did not complete".into(),
                    })
                }
            };
            state.deliver(result);
        });
        unsafe { writer.finishWritingWithCompletionHandler(&completion) };
    }

    fn deliver(&self, finish_result: Result<(), String>) {
        let result =
            finish_result.map(|()| self.encode.lock().unwrap().start.elapsed().as_millis() as u64);
        self.completion.encoded(Encoded {
            attempt: self.attempt,
            result,
        });
    }
}

impl Backend {
    fn supported() -> bool {
        let version = NSOperatingSystemVersion {
            majorVersion: 14,
            minorVersion: 0,
            patchVersion: 0,
        };
        NSProcessInfo::processInfo().isOperatingSystemAtLeastVersion(version)
    }

    fn window_number(window_entity: Entity) -> Option<u32> {
        WINIT_WINDOWS.with_borrow(|winit_windows| {
            let window = winit_windows.get_window(window_entity)?;
            let handle = window.window_handle().ok()?;
            let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
                return None;
            };
            let view: &NSView = unsafe { &*appkit.ns_view.as_ptr().cast::<NSView>() };
            Some(view.window()?.windowNumber() as u32)
        })
    }

    fn setup(
        content: *mut SCShareableContent,
        window_id: u32,
        request: &OpenRequest,
        completion: &Completion,
    ) {
        if content.is_null() {
            completion.opened(Opened {
                attempt: request.attempt,
                handle: None,
                result: Err("SCShareableContent unavailable".into()),
            });
            return;
        }
        let content = unsafe { &*content };
        let windows = unsafe { content.windows() };
        let Some(window) = windows
            .iter()
            .find(|window| unsafe { window.windowID() } == window_id)
        else {
            completion.opened(Opened {
                attempt: request.attempt,
                handle: None,
                result: Err("vmux window not shareable".into()),
            });
            return;
        };
        let filter = unsafe {
            SCContentFilter::initWithDesktopIndependentWindow(SCContentFilter::alloc(), &window)
        };
        let config = Self::configuration(request);
        let state = match RecordingState::prepare(request, completion.clone()) {
            Ok(state) => state,
            Err(error) => {
                completion.opened(Opened {
                    attempt: request.attempt,
                    handle: None,
                    result: Err(error),
                });
                return;
            }
        };
        state.attach(&filter, &config);
    }

    fn configuration(request: &OpenRequest) -> Retained<SCStreamConfiguration> {
        let config = unsafe { SCStreamConfiguration::new() };
        unsafe {
            config.setWidth(request.width as usize);
            config.setHeight(request.height as usize);
            config.setPixelFormat(PIXEL_FORMAT_BGRA);
            config.setMinimumFrameInterval(CMTime::new(1, request.frame_rate as i32));
            config.setShowsCursor(request.show_cursor);
            config.setQueueDepth(6);
            if let Some(crop) = request.crop {
                config.setSourceRect(CGRect::new(
                    CGPoint::new(crop.x as f64 / request.scale, crop.y as f64 / request.scale),
                    CGSize::new(crop.w as f64 / request.scale, crop.h as f64 / request.scale),
                ));
            }
        }
        config
    }
}

impl OpenCapture for Backend {
    fn open(&self, request: OpenRequest, completion: Completion) -> Result<(), String> {
        if !Self::supported() {
            return Err("recording requires macOS 14 or later".into());
        }
        if !unsafe { CGPreflightScreenCaptureAccess() } {
            unsafe { CGRequestScreenCaptureAccess() };
            return Err(PERMISSION_MSG.into());
        }
        let window_id =
            Self::window_number(request.window).ok_or("cannot resolve native window")?;
        let handler = RcBlock::new(
            move |content: *mut SCShareableContent, _error: *mut NSError| {
                Self::setup(content, window_id, &request, &completion);
            },
        );
        unsafe { SCShareableContent::getShareableContentWithCompletionHandler(&handler) };
        Ok(())
    }
}

impl CaptureControl for RecordingState {
    fn pause(&self) {
        self.encode.lock().unwrap().paused = true;
    }

    fn resume(&self) {
        self.encode.lock().unwrap().paused = false;
    }

    fn finish(self: Arc<Self>) {
        {
            let mut finalizing = self.finalizing.lock().unwrap();
            if *finalizing {
                return;
            }
            *finalizing = true;
        }
        let stream = self.stream.lock().unwrap().take();
        if let Some(stream) = stream {
            let state = self.clone();
            let completion = RcBlock::new(move |error: *mut NSError| {
                let error = if error.is_null() {
                    None
                } else {
                    Some(format!("stopCapture failed: {}", unsafe {
                        (*error).localizedDescription()
                    }))
                };
                state.clone().finish_writer(error);
            });
            unsafe { stream.0.stopCaptureWithCompletionHandler(Some(&completion)) };
        } else {
            self.finish_writer(None);
        }
    }
}
