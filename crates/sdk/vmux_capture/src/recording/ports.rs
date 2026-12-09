use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::task::Waker;
use std::time::Instant;

use bevy_ecs::prelude::*;
use crossbeam_channel::Receiver;
#[cfg(any(target_os = "macos", test))]
use crossbeam_channel::Sender;

use crate::CropRect;

#[derive(Component)]
pub(crate) struct CapturePorts {
    #[allow(unknown_lints, vmux_ecs_ownership)]
    pub(crate) backend: Arc<dyn OpenCapture>,
    pub(crate) opened: Receiver<Opened>,
    pub(crate) encoded: Receiver<Encoded>,
    pub(crate) completion: Completion,
}

impl CapturePorts {
    pub(crate) fn new(wake: Option<Waker>) -> Self {
        let (opened_tx, opened) = crossbeam_channel::unbounded();
        let (encoded_tx, encoded) = crossbeam_channel::unbounded();
        #[cfg(target_os = "macos")]
        let backend: Arc<dyn OpenCapture> = Arc::new(crate::driver::recording::Backend);
        #[cfg(not(target_os = "macos"))]
        let backend: Arc<dyn OpenCapture> = Arc::new(Backend);
        #[cfg(not(any(target_os = "macos", test)))]
        {
            drop(opened_tx);
            drop(encoded_tx);
        }
        Self {
            backend,
            opened,
            encoded,
            completion: Completion {
                #[cfg(any(target_os = "macos", test))]
                opened: opened_tx,
                #[cfg(any(target_os = "macos", test))]
                encoded: encoded_tx,
                wake: Arc::new(Mutex::new(wake)),
            },
        }
    }
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) struct OpenRequest {
    pub attempt: Entity,
    pub window: Entity,
    pub width: u32,
    pub height: u32,
    pub crop: Option<CropRect>,
    pub scale: f64,
    pub bitrate: i32,
    pub frame_rate: u32,
    pub show_cursor: bool,
    pub gif_fps: u32,
    pub gif_max_edge: u32,
    pub temp_mp4: PathBuf,
    pub temp_gif: Option<PathBuf>,
}

pub(crate) struct Opened {
    pub attempt: Entity,
    pub handle: Option<CaptureHandle>,
    pub result: Result<Instant, String>,
}

pub(crate) struct Encoded {
    pub attempt: Entity,
    pub result: Result<u64, String>,
}

#[derive(Clone)]
pub(crate) struct Completion {
    #[cfg(any(target_os = "macos", test))]
    opened: Sender<Opened>,
    #[cfg(any(target_os = "macos", test))]
    encoded: Sender<Encoded>,
    #[allow(unknown_lints, vmux_ecs_ownership)]
    wake: Arc<Mutex<Option<Waker>>>,
}

impl Completion {
    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn opened(&self, receipt: Opened) {
        if let Err(error) = self.opened.send(receipt)
            && let Some(handle) = error.0.handle
        {
            handle.0.finish();
        }
        self.wake();
    }

    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn encoded(&self, receipt: Encoded) {
        let _ = self.encoded.send(receipt);
        self.wake();
    }

    pub(crate) fn set_waker(&self, waker: &Waker) {
        let mut slot = self
            .wake
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if slot
            .as_ref()
            .is_none_or(|current| !current.will_wake(waker))
        {
            *slot = Some(waker.clone());
        }
    }

    pub(crate) fn wake(&self) {
        let waker = self
            .wake
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        if let Some(waker) = waker {
            waker.wake_by_ref();
        }
    }
}

pub(crate) trait OpenCapture: Send + Sync {
    fn open(&self, request: OpenRequest, completion: Completion) -> Result<(), String>;
}

pub(crate) trait CaptureControl: Send + Sync {
    fn pause(&self);
    fn resume(&self);
    fn finish(self: Arc<Self>);
}

#[derive(Component, Clone)]
#[allow(unknown_lints, vmux_ecs_ownership)]
pub(crate) struct CaptureHandle(pub(crate) Arc<dyn CaptureControl>);

impl CaptureHandle {
    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn new(handle: Arc<dyn CaptureControl>) -> Self {
        Self(handle)
    }
}

#[cfg(not(target_os = "macos"))]
struct Backend;

#[cfg(not(target_os = "macos"))]
impl OpenCapture for Backend {
    fn open(&self, _request: OpenRequest, _completion: Completion) -> Result<(), String> {
        Err("recording is only supported on macOS".into())
    }
}
