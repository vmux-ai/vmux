use std::path::PathBuf;

use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::channel::{ChannelReceiver, ChannelSender};

use crate::Target;

pub struct ScreenshotPlugin;

impl Plugin for ScreenshotPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ScreenshotRequest>()
            .add_message::<ScreenshotResponse>()
            .configure_sets(
                Update,
                (ScreenshotStage::Start, ScreenshotStage::Drain)
                    .chain()
                    .in_set(ScreenshotSet),
            )
            .add_plugins(crate::platform::PlatformCapturePlugin {
                screenshots: true,
                recording: false,
            })
            .add_systems(Startup, spawn_bridge)
            .add_systems(Update, drain.in_set(ScreenshotStage::Drain));
    }
}

#[vmux_ecs::system_set]
pub struct ScreenshotSet;

#[vmux_ecs::system_set]
pub(crate) enum ScreenshotStage {
    Start,
    Drain,
}

#[derive(Message, Clone, Debug)]
pub struct ScreenshotRequest {
    pub request_id: [u8; 16],
    pub target: Target,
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
pub struct ScreenshotResponse {
    pub request_id: [u8; 16],
    pub result: Result<CapturedScreenshot, String>,
}

#[derive(Component)]
pub(crate) struct ScreenshotBridge {
    pub(crate) tx: ChannelSender<ScreenshotResponse>,
    rx: ChannelReceiver<ScreenshotResponse>,
}

impl Default for ScreenshotBridge {
    fn default() -> Self {
        let (tx, rx) = ChannelSender::unbounded();
        Self { tx, rx: rx.0 }
    }
}

fn spawn_bridge(mut commands: Commands) {
    commands.spawn((Name::new("Screenshot capture"), ScreenshotBridge::default()));
}

fn drain(bridge: Query<&ScreenshotBridge>, mut writer: MessageWriter<ScreenshotResponse>) {
    let Ok(bridge) = bridge.single() else {
        return;
    };
    while let Some(response) = bridge.rx.try_recv() {
        writer.write(response);
    }
}

#[cfg(test)]
mod tests {
    use crate::platform::DownscaledPng;

    #[test]
    fn encode_downscaled_png_emits_png_header() {
        let img = image::RgbaImage::new(10, 10);
        let encoded = DownscaledPng::try_from((&img, 1568)).unwrap();
        assert_eq!((encoded.width, encoded.height), (10, 10));
        assert_eq!(&encoded.bytes[..4], &[137, 80, 78, 71]);
    }
}
