use std::fs::OpenOptions;
use std::io::BufWriter;
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use bevy_ecs::prelude::Entity;
use bevy_tasks::{IoTaskPool, Task, TaskPool, futures_lite::future};
use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchRetained};
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AllocAnyThread, DefinedClass, define_class, msg_send};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_media::{CMSampleBuffer, CMTime};
use objc2_foundation::NSError;
use objc2_screen_capture_kit::{
    SCContentFilter, SCShareableContent, SCStream, SCStreamConfiguration, SCStreamOutput,
    SCStreamOutputType,
};
use vmux_ecs::time::Clock;

use super::av_writer::SendCell;
use super::recording_encode::{EncodeConfig, EncodeState};
use super::{NativeWindow, ScreenCaptureAccess};
use crate::platform::gif_encode::{GifEncoder, GifFrame};
use crate::recording::lifecycle::Source;
use crate::recording::ports::{CaptureHandle, Completion, Encoded, OpenRequest, Opened};

const PIXEL_FORMAT_BGRA: u32 = 0x4247_5241;
const PERMISSION_MSG: &str = "Screen Recording permission required - grant it in System Settings > Privacy & Security > Screen Recording, then call record_start again.";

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

#[derive(Clone)]
pub(crate) struct RecordingHandle(Arc<RecordingState>);

impl RecordingHandle {
    pub(crate) fn open(request: OpenRequest, completion: Completion) -> Result<(), String> {
        let access = ScreenCaptureAccess::MACOS_14;
        if !access.os_supported() {
            return Err("recording requires macOS 14 or later".into());
        }
        if !access.preflight() {
            access.request();
            return Err(PERMISSION_MSG.into());
        }
        let window_id = NativeWindow(request.window)
            .number()
            .ok_or("cannot resolve native window")?;
        let setup = StreamSetup {
            window_id,
            request,
            completion,
        };
        let handler = RcBlock::new(
            move |content: *mut SCShareableContent, _error: *mut NSError| {
                setup.start(content);
            },
        );
        unsafe { SCShareableContent::getShareableContentWithCompletionHandler(&handler) };
        Ok(())
    }

    pub(crate) fn pause(&self) {
        self.0
            .encode
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .paused = true;
    }

    pub(crate) fn resume(&self) {
        self.0
            .encode
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .paused = false;
    }

    pub(crate) fn finish(&self) {
        let state = self.0.clone();
        {
            let mut finalizing = state
                .finalizing
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if *finalizing {
                return;
            }
            *finalizing = true;
        }
        let stream = state
            .stream
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(stream) = stream {
            let callback_state = state.clone();
            let completion = RcBlock::new(move |error: *mut NSError| {
                let error = if error.is_null() {
                    None
                } else {
                    Some(format!("stopCapture failed: {}", unsafe {
                        (*error).localizedDescription()
                    }))
                };
                callback_state.clone().finish_writer(error);
            });
            unsafe { stream.0.stopCaptureWithCompletionHandler(Some(&completion)) };
        } else {
            state.finish_writer(None);
        }
    }
}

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
            state
                .encode
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .append_sample(sample);
        }
    }
);

impl TryFrom<(&OpenRequest, Completion)> for RecordingState {
    type Error = String;

    fn try_from((request, completion): (&OpenRequest, Completion)) -> Result<Self, Self::Error> {
        let (gif_tx, gif_rx) = match &request.temp_gif {
            Some(_) => {
                let (tx, rx) = sync_channel::<GifFrame>(8);
                (Some(tx), Some(rx))
            }
            None => (None, None),
        };
        let encode = EncodeState::try_from(EncodeConfig {
            temp_mp4: request.temp_mp4.clone(),
            width: request.width,
            height: request.height,
            bitrate: request.bitrate,
            start: Clock::real().now(),
            gif_tx,
            gif_fps: request.gif_fps,
            gif_max_edge: request.gif_max_edge,
        })?;
        let gif_join = match (request.temp_gif.clone(), gif_rx) {
            (Some(path), Some(rx)) => {
                let encoder = GifEncoder {
                    rx,
                    fps: request.gif_fps,
                };
                Some(IoTaskPool::get_or_init(TaskPool::new).spawn(async move {
                    encoder.run(move || {
                        let file = OpenOptions::new()
                            .write(true)
                            .create_new(true)
                            .open(&path)?;
                        Ok(BufWriter::new(file))
                    })
                }))
            }
            _ => None,
        };
        Ok(Self {
            stream: Mutex::new(None),
            encode: Mutex::new(encode),
            gif_join: Mutex::new(gif_join),
            _queue: SendCell(DispatchQueue::new("ai.vmux.recording", None)),
            _delegate: Mutex::new(None),
            attempt: request.attempt,
            completion,
            finalizing: Mutex::new(false),
        })
    }
}

impl RecordingState {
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
                handle: Some(CaptureHandle::from(RecordingHandle(self.clone()))),
                result: Err(format!("addStreamOutput failed: {error:?}")),
            });
            return;
        }
        *self.stream.lock().unwrap_or_else(PoisonError::into_inner) =
            Some(SendCell(stream.clone()));
        *self
            ._delegate
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(SendCell(delegate));
        let state = self.clone();
        let start_block = RcBlock::new(move |error: *mut NSError| {
            let result = if error.is_null() {
                Ok(state
                    .encode
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .start)
            } else {
                let description = unsafe { (*error).localizedDescription() };
                Err(format!("startCapture failed: {description}"))
            };
            state.completion.opened(Opened {
                attempt: state.attempt,
                handle: Some(CaptureHandle::from(RecordingHandle(state.clone()))),
                result,
            });
        });
        unsafe { stream.startCaptureWithCompletionHandler(Some(&start_block)) };
    }

    fn finish_writer(self: Arc<Self>, stream_error: Option<String>) {
        let (appended, writer) = self
            .encode
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .begin_finish();
        let gif_error = self
            .gif_join
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .and_then(|task| future::block_on(task).err());
        if appended == 0 {
            writer.cancel();
            self.deliver(Err(
                "recording captured no frames (grant Screen Recording permission and retry)".into(),
            ));
            return;
        }
        let state = self.clone();
        writer.finish_writing(stream_error.or(gif_error), move |result| {
            state.deliver(result);
        });
    }

    fn deliver(&self, finish_result: Result<(), String>) {
        let start = self
            .encode
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .start;
        let result = finish_result.map(|()| Clock::real().elapsed_since(start).as_millis() as u64);
        self.completion.encoded(Encoded {
            attempt: self.attempt,
            result,
        });
    }
}

struct StreamSetup {
    window_id: u32,
    request: OpenRequest,
    completion: Completion,
}

impl StreamSetup {
    fn start(&self, content: *mut SCShareableContent) {
        if content.is_null() {
            self.completion.opened(Opened {
                attempt: self.request.attempt,
                handle: None,
                result: Err("SCShareableContent unavailable".into()),
            });
            return;
        }
        let content = unsafe { &*content };
        let windows = unsafe { content.windows() };
        let Some(window) = windows
            .iter()
            .find(|window| unsafe { window.windowID() } == self.window_id)
        else {
            self.completion.opened(Opened {
                attempt: self.request.attempt,
                handle: None,
                result: Err("vmux window not shareable".into()),
            });
            return;
        };
        let filter = unsafe {
            SCContentFilter::initWithDesktopIndependentWindow(SCContentFilter::alloc(), &window)
        };
        let config = self.configuration();
        let state = match RecordingState::try_from((&self.request, self.completion.clone())) {
            Ok(state) => Arc::new(state),
            Err(error) => {
                self.completion.opened(Opened {
                    attempt: self.request.attempt,
                    handle: None,
                    result: Err(error),
                });
                return;
            }
        };
        state.attach(&filter, &config);
    }

    fn configuration(&self) -> Retained<SCStreamConfiguration> {
        let config = unsafe { SCStreamConfiguration::new() };
        unsafe {
            config.setWidth(self.request.width as usize);
            config.setHeight(self.request.height as usize);
            config.setPixelFormat(PIXEL_FORMAT_BGRA);
            config.setMinimumFrameInterval(CMTime::new(1, self.request.frame_rate as i32));
            config.setShowsCursor(self.request.show_cursor);
            config.setQueueDepth(6);
            if let Some(crop) = self.request.crop {
                config.setSourceRect(CGRect::new(
                    CGPoint::new(
                        crop.x as f64 / self.request.scale,
                        crop.y as f64 / self.request.scale,
                    ),
                    CGSize::new(
                        crop.w as f64 / self.request.scale,
                        crop.h as f64 / self.request.scale,
                    ),
                ));
            }
        }
        config
    }
}
