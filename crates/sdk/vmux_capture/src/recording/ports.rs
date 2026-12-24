use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::task::Waker;
use std::time::Instant;

use bevy_ecs::prelude::*;
use crossbeam_channel::{Receiver, Sender};

use crate::CropRect;

#[derive(Component)]
pub(crate) struct CapturePorts {
    pub(crate) opened: Receiver<Opened>,
    pub(crate) encoded: Receiver<Encoded>,
    pub(crate) completion: Completion,
}

impl From<Option<Waker>> for CapturePorts {
    fn from(wake: Option<Waker>) -> Self {
        let (opened_tx, opened) = crossbeam_channel::unbounded();
        let (encoded_tx, encoded) = crossbeam_channel::unbounded();
        Self {
            opened,
            encoded,
            completion: Completion {
                opened: opened_tx,
                encoded: encoded_tx,
                wake: Arc::new(Mutex::new(wake)),
            },
        }
    }
}

#[allow(dead_code)]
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
    #[allow(dead_code)]
    opened: Sender<Opened>,
    #[allow(dead_code)]
    encoded: Sender<Encoded>,
    wake: Arc<Mutex<Option<Waker>>>,
}

impl Completion {
    #[allow(dead_code)]
    pub(crate) fn opened(&self, receipt: Opened) {
        if let Err(error) = self.opened.send(receipt)
            && let Some(handle) = error.0.handle
        {
            handle.0.finish();
        }
        self.wake();
    }

    #[allow(dead_code)]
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

#[cfg(test)]
pub(crate) trait OpenCapture: Send + Sync {
    fn open(&self, request: OpenRequest, completion: Completion) -> Result<(), String>;
}

#[cfg(test)]
#[derive(Resource)]
pub(crate) struct TestOpenBackend(pub(crate) Arc<dyn OpenCapture>);

#[cfg(not(test))]
#[derive(Component, Clone)]
pub(crate) struct CaptureHandle(pub(crate) crate::platform::RecordingHandle);

#[cfg(not(test))]
impl From<crate::platform::RecordingHandle> for CaptureHandle {
    fn from(handle: crate::platform::RecordingHandle) -> Self {
        Self(handle)
    }
}

#[cfg(test)]
#[derive(Clone)]
pub(crate) enum TestCaptureHandle {
    Native(crate::platform::RecordingHandle),
    Mock {
        pause: Arc<dyn Fn() + Send + Sync>,
        resume: Arc<dyn Fn() + Send + Sync>,
        finish: Arc<dyn Fn() + Send + Sync>,
    },
}

#[cfg(test)]
impl TestCaptureHandle {
    pub(crate) fn new(
        pause: impl Fn() + Send + Sync + 'static,
        resume: impl Fn() + Send + Sync + 'static,
        finish: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        Self::Mock {
            pause: Arc::new(pause),
            resume: Arc::new(resume),
            finish: Arc::new(finish),
        }
    }

    pub(crate) fn pause(&self) {
        match self {
            Self::Native(handle) => handle.pause(),
            Self::Mock { pause, .. } => pause(),
        }
    }

    pub(crate) fn resume(&self) {
        match self {
            Self::Native(handle) => handle.resume(),
            Self::Mock { resume, .. } => resume(),
        }
    }

    pub(crate) fn finish(&self) {
        match self {
            Self::Native(handle) => handle.finish(),
            Self::Mock { finish, .. } => finish(),
        }
    }
}

#[cfg(test)]
#[derive(Component, Clone)]
pub(crate) struct CaptureHandle(pub(crate) TestCaptureHandle);

#[cfg(test)]
impl From<crate::platform::RecordingHandle> for CaptureHandle {
    fn from(handle: crate::platform::RecordingHandle) -> Self {
        Self(TestCaptureHandle::Native(handle))
    }
}

#[cfg(test)]
impl From<TestCaptureHandle> for CaptureHandle {
    fn from(handle: TestCaptureHandle) -> Self {
        Self(handle)
    }
}
