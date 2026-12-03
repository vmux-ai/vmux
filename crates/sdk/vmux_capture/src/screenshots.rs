use std::path::PathBuf;
use std::sync::Arc;

use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::NonSendMarker;
use crossbeam_channel::{Receiver, Sender};
use vmux_ecs::JobWake;
use vmux_ecs::time::TimeWake;

use crate::driver::screenshot::NativeScreenshot;
use crate::{CaptureTarget, WakeFn};

pub struct ScreenshotPlugin;

impl Plugin for ScreenshotPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<CaptureScreenshotRequest>()
            .add_message::<CaptureScreenshotResponse>()
            .add_systems(Startup, spawn_bridge)
            .add_systems(
                Update,
                (start_screenshots, drain_screenshots)
                    .chain()
                    .in_set(ScreenshotSet),
            );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ScreenshotSet;

#[derive(Message, Clone, Debug)]
pub struct CaptureScreenshotRequest {
    pub request_id: [u8; 16],
    pub target: CaptureTarget,
    pub output_dir: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapturedScreenshot {
    pub path: PathBuf,
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

#[derive(Message, Clone, Debug)]
pub struct CaptureScreenshotResponse {
    pub request_id: [u8; 16],
    pub result: Result<CapturedScreenshot, String>,
}

#[derive(Component)]
struct ScreenshotBridge {
    tx: Sender<CaptureScreenshotResponse>,
    rx: Receiver<CaptureScreenshotResponse>,
}

impl Default for ScreenshotBridge {
    fn default() -> Self {
        let (tx, rx) = crossbeam_channel::unbounded();
        Self { tx, rx }
    }
}

fn spawn_bridge(mut commands: Commands) {
    commands.spawn((Name::new("Screenshot capture"), ScreenshotBridge::default()));
}

fn start_screenshots(
    _non_send: NonSendMarker,
    mut reader: MessageReader<CaptureScreenshotRequest>,
    bridge: Query<&ScreenshotBridge>,
    job_wake: Option<Res<JobWake>>,
    time_wake: Option<Res<TimeWake>>,
) {
    let Ok(bridge) = bridge.single() else {
        return;
    };
    let wake = job_wake
        .map(|wake| wake.0.clone())
        .or_else(|| time_wake.map(|wake| wake.0.clone()))
        .map(|waker| Arc::new(move || waker.wake_by_ref()) as WakeFn);
    for req in reader.read() {
        NativeScreenshot::capture(
            req.target.window,
            req.target.size.width,
            req.target.size.height,
            req.target.crop,
            req.request_id,
            req.output_dir.clone(),
            bridge.tx.clone(),
            wake.clone(),
        );
    }
}

fn drain_screenshots(
    bridge: Query<&ScreenshotBridge>,
    mut writer: MessageWriter<CaptureScreenshotResponse>,
) {
    let Ok(bridge) = bridge.single() else {
        return;
    };
    while let Ok(response) = bridge.rx.try_recv() {
        writer.write(response);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_downscaled_png_emits_png_header() {
        let img = image::RgbaImage::new(10, 10);
        let (png, w, h) = NativeScreenshot::encode_downscaled_png(&img, 1568).unwrap();
        assert_eq!((w, h), (10, 10));
        assert_eq!(&png[..4], &[137, 80, 78, 71]);
    }
}
