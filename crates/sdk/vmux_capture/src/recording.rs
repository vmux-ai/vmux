use std::path::PathBuf;

use bevy_ecs::prelude::*;

pub use lifecycle::{RecordingPlugin, RecordingSet};

pub(crate) mod gif_encode;
pub(crate) mod lifecycle;
pub(crate) mod ports;

pub(crate) const GIF_FPS: u32 = 12;
pub(crate) const GIF_MAX_EDGE: u32 = 800;
pub(crate) const RECORDING_MAX_EDGE: u32 = 1920;
pub(crate) const RECORDING_BITRATE_BPS: i32 = 12_000_000;

#[derive(Component, Default, Clone, Copy, PartialEq, Eq, Debug)]
pub enum RecordingStatus {
    #[default]
    Idle,
    Recording,
    Paused,
}

#[derive(Message, Clone, Debug)]
pub struct CaptureRecordingStartRequest {
    pub request_id: [u8; 16],
    pub target: crate::CaptureTarget,
    pub output_dir: PathBuf,
    pub temporary_root: PathBuf,
    pub gif: bool,
    pub max_secs: u32,
    pub show_cursor: bool,
}

#[derive(Message, Clone, Debug)]
pub struct CaptureRecordingStartResponse {
    pub request_id: [u8; 16],
    pub result: Result<u32, String>,
}

#[derive(Message, Clone, Copy, Debug)]
pub struct CaptureRecordingPauseRequest;

#[derive(Message, Clone, Copy, Debug)]
pub struct CaptureRecordingResumeRequest;

#[derive(Message, Clone, Copy, Debug)]
pub struct CaptureRecordingFinishRequest;

#[derive(Message, Clone, Debug)]
pub struct CaptureRecordingCancelRequest {
    pub reason: Option<String>,
}

#[derive(Message, Clone, Debug)]
pub struct CaptureRecordingStopRequest {
    pub request_id: [u8; 16],
    pub dir: Option<PathBuf>,
    pub name: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapturedRecording {
    pub mp4_path: PathBuf,
    pub gif_path: Option<PathBuf>,
    pub duration_ms: u64,
    pub bytes: u64,
    pub auto_stopped: bool,
}

#[derive(Message, Clone, Debug)]
pub struct CaptureRecordingStopResponse {
    pub request_id: [u8; 16],
    pub result: Result<CapturedRecording, String>,
}

#[allow(dead_code)]
#[derive(Clone, Copy)]
pub(crate) struct GifSampling {
    elapsed_ms: u64,
    last_sampled_ms: Option<u64>,
    fps: u32,
}

#[allow(dead_code)]
impl GifSampling {
    pub(crate) fn new(elapsed_ms: u64, last_sampled_ms: Option<u64>, fps: u32) -> Self {
        Self {
            elapsed_ms,
            last_sampled_ms,
            fps,
        }
    }

    pub(crate) fn should_sample(&self) -> bool {
        let interval = (1000 / self.fps.max(1)) as u64;
        match self.last_sampled_ms {
            None => true,
            Some(last) => self.elapsed_ms.saturating_sub(last) >= interval,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gif_sampling_respects_fps() {
        assert!(GifSampling::new(0, None, 12).should_sample());
        assert!(!GifSampling::new(40, Some(0), 12).should_sample());
        assert!(GifSampling::new(90, Some(0), 12).should_sample());
    }
}
