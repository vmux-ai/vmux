use bevy::prelude::*;
use crossbeam_channel::Receiver;
#[cfg(any(target_os = "macos", test))]
use crossbeam_channel::Sender;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use crate::capture_output::CropRect;

#[derive(Component)]
pub(crate) struct CapturePorts {
    #[allow(unknown_lints, vmux_ecs_ownership)]
    backend: Arc<dyn OpenCapture>,
    opened: Receiver<Opened>,
    encoded: Receiver<Encoded>,
    completion: Completion,
}

impl CapturePorts {
    pub(crate) fn new(wake: Option<crate::recording::WakeFn>) -> Self {
        let (opened_tx, opened) = crossbeam_channel::unbounded();
        let (encoded_tx, encoded) = crossbeam_channel::unbounded();
        #[cfg(target_os = "macos")]
        let backend: Arc<dyn OpenCapture> = Arc::new(crate::recording::macos::Backend);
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
                wake,
            },
        }
    }

    pub(crate) fn open(&self, request: OpenRequest) -> Result<(), String> {
        self.backend.open(request, self.completion.clone())
    }

    pub(crate) fn opened(&self) -> Option<Opened> {
        self.opened.try_recv().ok()
    }

    pub(crate) fn encoded(&self) -> Option<Encoded> {
        self.encoded.try_recv().ok()
    }

    pub(crate) fn wake(&self) {
        self.completion.wake();
    }

    #[cfg(test)]
    pub(crate) fn replace_backend(&mut self, backend: Arc<dyn OpenCapture>) {
        self.backend = backend;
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
    wake: Option<crate::recording::WakeFn>,
}

impl Completion {
    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn opened(&self, receipt: Opened) {
        if let Err(error) = self.opened.send(receipt)
            && let Some(handle) = error.0.handle
        {
            handle.finish();
        }
        self.wake();
    }

    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn encoded(&self, receipt: Encoded) {
        let _ = self.encoded.send(receipt);
        self.wake();
    }

    fn wake(&self) {
        if let Some(wake) = &self.wake {
            wake();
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
pub(crate) struct CaptureHandle(Arc<dyn CaptureControl>);

impl CaptureHandle {
    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn new(handle: Arc<dyn CaptureControl>) -> Self {
        Self(handle)
    }

    pub(crate) fn pause(&self) {
        self.0.pause();
    }

    pub(crate) fn resume(&self) {
        self.0.resume();
    }

    pub(crate) fn finish(&self) {
        self.0.clone().finish();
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
