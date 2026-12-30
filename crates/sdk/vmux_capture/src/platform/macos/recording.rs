use std::fs::OpenOptions;
use std::io::BufWriter;
use std::iter::once;
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use bevy_ecs::prelude::Entity;
use bevy_tasks::{IoTaskPool, Task, TaskPool, futures_lite::future};
use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchRetained};
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AllocAnyThread, DefinedClass, define_class, msg_send};
use objc2_av_foundation::{AVAssetWriter, AVAssetWriterStatus};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_media::{CMSampleBuffer, CMTime};
use objc2_foundation::NSError;
use objc2_screen_capture_kit::{
    SCContentFilter, SCShareableContent, SCStream, SCStreamConfiguration, SCStreamOutput,
    SCStreamOutputType,
};
use vmux_ecs::time::Clock;

use super::av_writer::{AvWriterFinish, SendCell};
use super::recording_encode::{EncodeConfig, EncodeState};
use super::{NativeWindow, ScreenCaptureAccess, ScreenCaptureReady};
use crate::platform::gif_encode::{GifEncoded, GifEncoder, GifFrame};
use crate::platform::{CompletionDelivered, RecordingControlApplied};
use crate::recording::lifecycle::{OpenSubmissionOutcome, Source};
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

impl From<(OpenRequest, Completion)> for OpenSubmissionOutcome {
    fn from((request, completion): (OpenRequest, Completion)) -> Self {
        if let Err(error) = ScreenCaptureReady::try_from((
            ScreenCaptureAccess::MACOS_14,
            "recording requires macOS 14 or later",
            PERMISSION_MSG,
        )) {
            return Self(Err(error));
        }
        let Some(window_id) = Option::<u32>::from(NativeWindow(request.window)) else {
            return Self(Err("cannot resolve native window".into()));
        };
        let handler = RcBlock::new(
            move |content: *mut SCShareableContent, _error: *mut NSError| {
                if let Err((handle, error)) = SendCell::<Retained<SCStream>>::try_from((
                    window_id,
                    &request,
                    &completion,
                    content,
                )) {
                    let _ = CompletionDelivered::from((
                        &completion,
                        Opened {
                            attempt: request.attempt,
                            handle,
                            result: Err(error),
                        },
                    ));
                }
            },
        );
        unsafe { SCShareableContent::getShareableContentWithCompletionHandler(&handler) };
        Self(Ok(()))
    }
}

impl From<(&RecordingHandle, bool)> for RecordingControlApplied {
    fn from((handle, paused): (&RecordingHandle, bool)) -> Self {
        handle
            .0
            .encode
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .paused = paused;
        Self
    }
}

impl From<&RecordingHandle> for () {
    fn from(handle: &RecordingHandle) {
        let state = handle.0.clone();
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
                let _ = AvWriterFinish::from((callback_state.clone(), error));
            });
            unsafe { stream.0.stopCaptureWithCompletionHandler(Some(&completion)) };
        } else {
            let _ = AvWriterFinish::from((state, None));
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
                .extend(once(sample));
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
                    GifEncoded::try_from((encoder, move || {
                        let file = OpenOptions::new()
                            .write(true)
                            .create_new(true)
                            .open(&path)?;
                        Ok(BufWriter::new(file))
                    }))
                    .map(|_| ())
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

impl TryFrom<(u32, *mut SCShareableContent)> for SendCell<Retained<SCContentFilter>> {
    type Error = String;

    fn try_from((window_id, content): (u32, *mut SCShareableContent)) -> Result<Self, Self::Error> {
        if content.is_null() {
            return Err("SCShareableContent unavailable".into());
        }
        let content = unsafe { &*content };
        let windows = unsafe { content.windows() };
        let Some(window) = windows
            .iter()
            .find(|window| unsafe { window.windowID() } == window_id)
        else {
            return Err("vmux window not shareable".into());
        };
        Ok(Self(unsafe {
            SCContentFilter::initWithDesktopIndependentWindow(SCContentFilter::alloc(), &window)
        }))
    }
}

impl From<&OpenRequest> for SendCell<Retained<SCStreamConfiguration>> {
    fn from(request: &OpenRequest) -> Self {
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
        Self(config)
    }
}

impl TryFrom<(u32, &OpenRequest, &Completion, *mut SCShareableContent)>
    for SendCell<Retained<SCStream>>
{
    type Error = (Option<CaptureHandle>, String);

    fn try_from(
        (window_id, request, completion, content): (
            u32,
            &OpenRequest,
            &Completion,
            *mut SCShareableContent,
        ),
    ) -> Result<Self, Self::Error> {
        let filter = SendCell::<Retained<SCContentFilter>>::try_from((window_id, content))
            .map_err(|error| (None, error))?;
        let configuration = SendCell::<Retained<SCStreamConfiguration>>::from(request);
        let state = Arc::new(
            RecordingState::try_from((request, completion.clone()))
                .map_err(|error| (None, error))?,
        );
        let delegate = StreamOutput::alloc().set_ivars((
            vmux_ecs::EntityTarget::new(state.attempt),
            Arc::downgrade(&state),
        ));
        let delegate: Retained<StreamOutput> = unsafe { msg_send![super(delegate), init] };
        let stream = unsafe {
            SCStream::initWithFilter_configuration_delegate(
                SCStream::alloc(),
                &filter.0,
                &configuration.0,
                None,
            )
        };
        if let Err(error) = unsafe {
            stream.addStreamOutput_type_sampleHandlerQueue_error(
                ProtocolObject::from_ref(&*delegate),
                SCStreamOutputType::Screen,
                Some(&state._queue.0),
            )
        } {
            return Err((
                Some(CaptureHandle::from(RecordingHandle(state))),
                format!("addStreamOutput failed: {error:?}"),
            ));
        }
        *state.stream.lock().unwrap_or_else(PoisonError::into_inner) =
            Some(SendCell(stream.clone()));
        *state
            ._delegate
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(SendCell(delegate));
        let callback_state = state.clone();
        let start_block = RcBlock::new(move |error: *mut NSError| {
            let result = if error.is_null() {
                Ok(callback_state
                    .encode
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .start)
            } else {
                let description = unsafe { (*error).localizedDescription() };
                Err(format!("startCapture failed: {description}"))
            };
            let _ = CompletionDelivered::from((
                &callback_state.completion,
                Opened {
                    attempt: callback_state.attempt,
                    handle: Some(CaptureHandle::from(RecordingHandle(callback_state.clone()))),
                    result,
                },
            ));
        });
        unsafe { stream.startCaptureWithCompletionHandler(Some(&start_block)) };
        Ok(Self(stream))
    }
}

impl From<(Arc<RecordingState>, Option<String>)> for AvWriterFinish {
    fn from((state, stream_error): (Arc<RecordingState>, Option<String>)) -> Self {
        let finish =
            AvWriterFinish::from(&mut *state.encode.lock().unwrap_or_else(PoisonError::into_inner));
        let gif_error = state
            .gif_join
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .and_then(|task| future::block_on(task).err());
        if finish.appended == 0 {
            unsafe { finish.writer.0.cancelWriting() };
            let _ = CompletionDelivered::from((
                &state.completion,
                Encoded {
                    attempt: state.attempt,
                    result: Err(
                        "recording captured no frames (grant Screen Recording permission and retry)"
                            .into(),
                    ),
                },
            ));
            return finish;
        }
        let prior_error = stream_error.or(gif_error);
        let status_result = |writer: &AVAssetWriter, prior: Option<&str>| -> Result<(), String> {
            if let Some(error) = prior {
                return Err(error.to_string());
            }
            if unsafe { writer.status() } == AVAssetWriterStatus::Completed {
                return Ok(());
            }
            let error = unsafe { writer.error() };
            Err(match error {
                Some(error) => format!("recording writer failed: {}", error.localizedDescription()),
                None => "recording writer did not complete".into(),
            })
        };
        let deliver = |target: &RecordingState, finish_result: Result<(), String>| {
            let start = target
                .encode
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .start;
            let result =
                finish_result.map(|()| Clock::real().elapsed_since(start).as_millis() as u64);
            let _ = CompletionDelivered::from((
                &target.completion,
                Encoded {
                    attempt: target.attempt,
                    result,
                },
            ));
        };
        if unsafe { finish.writer.0.status() } != AVAssetWriterStatus::Writing {
            deliver(
                &state,
                status_result(&finish.writer.0, prior_error.as_deref()),
            );
            return finish;
        }
        let observed = finish.clone();
        let completion = RcBlock::new(move || {
            deliver(
                &state,
                status_result(&observed.writer.0, prior_error.as_deref()),
            );
        });
        unsafe {
            finish
                .writer
                .0
                .finishWritingWithCompletionHandler(&completion)
        };
        finish
    }
}
