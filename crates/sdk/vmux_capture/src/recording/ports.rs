use std::path::PathBuf;
#[cfg(test)]
use std::sync::Arc;
use std::task::Waker;
use std::time::Instant;

use bevy_ecs::prelude::*;
use vmux_ecs::channel::{AsyncChannel, ChannelSender};

use crate::CropRect;
pub(crate) use crate::platform::Completion;
#[cfg(test)]
use crate::platform::RecordingControlApplied;

#[derive(Component)]
pub(crate) struct CapturePorts {
    pub(crate) opened: AsyncChannel<Opened>,
    pub(crate) encoded: AsyncChannel<Encoded>,
    pub(crate) completion: Completion,
    pub(crate) wake: Option<Waker>,
}

impl From<Option<Waker>> for CapturePorts {
    fn from(wake: Option<Waker>) -> Self {
        let (opened_tx, opened) = match wake.clone() {
            Some(waker) => ChannelSender::unbounded_with_waker(waker),
            None => ChannelSender::unbounded(),
        };
        let (encoded_tx, encoded) = match wake.clone() {
            Some(waker) => ChannelSender::unbounded_with_waker(waker),
            None => ChannelSender::unbounded(),
        };
        Self {
            opened,
            encoded,
            completion: Completion::from((opened_tx, encoded_tx)),
            wake,
        }
    }
}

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
impl From<(&TestCaptureHandle, bool)> for RecordingControlApplied {
    fn from((handle, paused): (&TestCaptureHandle, bool)) -> Self {
        match handle {
            TestCaptureHandle::Native(handle) => Self::from((handle, paused)),
            TestCaptureHandle::Mock { pause, resume, .. } => {
                if paused {
                    pause();
                } else {
                    resume();
                }
                Self
            }
        }
    }
}

#[cfg(test)]
impl From<&TestCaptureHandle> for () {
    fn from(handle: &TestCaptureHandle) {
        match handle {
            TestCaptureHandle::Native(handle) => {
                let () = <()>::from(handle);
            }
            TestCaptureHandle::Mock { finish, .. } => finish(),
        }
    }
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
