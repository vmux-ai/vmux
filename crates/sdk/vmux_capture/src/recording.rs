use std::path::PathBuf;

use bevy_ecs::prelude::*;

pub use lifecycle::{RecordingPlugin, RecordingSet};

pub(crate) mod lifecycle;
pub(crate) mod ports;

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) const GIF_FPS: u32 = 12;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) const GIF_MAX_EDGE: u32 = 800;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) const RECORDING_MAX_EDGE: u32 = 1920;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) const RECORDING_BITRATE_BPS: i32 = 12_000_000;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) const PERMISSION_MSG: &str = "Screen Recording permission required - grant it in System Settings > Privacy & Security > Screen Recording, then call record_start again.";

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

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Copy)]
pub(crate) struct GifSampling {
    elapsed_ms: u64,
    last_sampled_ms: Option<u64>,
    fps: u32,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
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

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[allow(unknown_lints, vmux_ecs_ownership)]
pub(crate) struct BgraFrame(Vec<u8>);

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl BgraFrame {
    pub(crate) fn new(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }

    pub(crate) fn rgba(&self) -> Vec<u8> {
        let mut output = vec![0u8; self.0.len()];
        for (index, pixel) in self.0.chunks_exact(4).enumerate() {
            let offset = index * 4;
            output[offset] = pixel[2];
            output[offset + 1] = pixel[1];
            output[offset + 2] = pixel[0];
            output[offset + 3] = pixel[3];
        }
        output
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

    #[test]
    fn bgra_to_rgba_swaps_channels() {
        let bgra = vec![1u8, 2, 3, 4];
        assert_eq!(BgraFrame::new(bgra).rgba(), vec![3, 2, 1, 4]);
    }
}
