use bevy_ecs::prelude::*;
use dioxus::prelude::{component, *};
use vmux_capture::recording::{RecordingPlugin, RecordingStatus};
use vmux_capture::screenshots::ScreenshotPlugin;
use vmux_capture::{CaptureSize, CropRect};
use vmux_sdk::prelude::*;

fn main() {
    let mut config = DesktopConfig {
        title: ("SDK Primitive: Capture").into(),
        width: 680,
        height: 460,
        startup_page: Some(&CAPTURE_PAGE),
        stylesheet: Some((vmux_examples::STYLESHEET).into()),
        ..Default::default()
    };
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config.headless = true;
    }
    App::new()
        .add_plugins((
            DefaultPlugins.set(DesktopPlugin::new(config)),
            ScreenshotPlugin,
            RecordingPlugin,
            CaptureExamplePlugin,
        ))
        .run();
}

static CAPTURE_PAGE: Page = Page {
    url: "app://primitive-capture/",
    component: CaptureView,
    title: "Screen Capture",
    permissions: &[
        CaptureDemoUiState::PERMISSION,
        AdjustTargetEvent::PERMISSION,
    ],
    ..Page::DEFAULT
};

struct CaptureExamplePlugin;

impl Plugin for CaptureExamplePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<CaptureDemoUiState, AdjustTargetEvent>::default())
            .init_resource::<DemoGeometry>()
            .add_observer(on_adjust_target)
            .add_systems(Update, publish_state);
    }
}

#[component]
fn CaptureView() -> Element {
    let binding = use_ui_state::<CaptureDemoUiState>();
    let state = binding.state.read().clone();
    rsx! {
        div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans p-6 space-y-5",
            div { class: "space-y-1",
                h1 { class: "text-xl font-semibold tracking-tight", "vmux_capture" }
                p { class: "text-xs text-zinc-400",
                    "Inspect RecordingStatus, CaptureSize downscaling, and clamped CropRect bounds with ScreenshotPlugin and RecordingPlugin."
                }
            }
            div { class: "flex flex-wrap gap-2",
                for (label, w, h, max_edge) in [
                    ("1080p -> 800px", 1920u32, 1080u32, 800u32),
                    ("Retina -> 1280px", 2880u32, 1800u32, 1280u32),
                    ("Square -> 640px", 1000u32, 1000u32, 640u32),
                ] {
                    button {
                        class: "rounded-md border border-zinc-700 bg-zinc-900 hover:bg-zinc-800 px-3 py-1.5 text-xs text-zinc-200 cursor-pointer",
                        onclick: move |_| {
                            let _ = send_ui_event(&AdjustTargetEvent {
                                width: w,
                                height: h,
                                max_edge,
                            });
                        },
                        "{label}"
                    }
                }
            }
            div { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-4 space-y-2 text-xs font-mono",
                div { class: "flex justify-between",
                    span { class: "text-zinc-500", "recording_status" }
                    span { class: "text-zinc-100", "{state.status}" }
                }
                div { class: "flex justify-between",
                    span { class: "text-zinc-500", "source" }
                    span { class: "text-zinc-100", "{state.source}" }
                }
                div { class: "flex justify-between",
                    span { class: "text-zinc-500", "downscaled" }
                    span { class: "text-zinc-100", "{state.downscaled}" }
                }
                div { class: "flex justify-between",
                    span { class: "text-zinc-500", "clamped_crop" }
                    span { class: "text-zinc-100", "{state.crop}" }
                }
            }
        }
    }
}

fn on_adjust_target(trigger: On<UiEvent<AdjustTargetEvent>>, mut geometry: ResMut<DemoGeometry>) {
    geometry.width = trigger.event().width;
    geometry.height = trigger.event().height;
    geometry.max_edge = trigger.event().max_edge;
}

fn publish_state(
    geometry: Res<DemoGeometry>,
    status: Query<&RecordingStatus>,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    mut writer: UiStateWriter<CaptureDemoUiState>,
) {
    let source = CaptureSize::from((geometry.width, geometry.height));
    let scaled = CaptureSize::from((source, geometry.max_edge));
    let crop = CropRect::from((120.0, 80.0, 900.0, 600.0, source));
    let recording_status = status
        .single()
        .map(|s| format!("{s:?}"))
        .unwrap_or_else(|_| "Idle".to_string());
    writer.sync_all(
        pages,
        &CaptureDemoUiState {
            status: recording_status,
            source: format!("{}x{}", source.width, source.height),
            downscaled: format!(
                "{}x{} (max {})",
                scaled.width, scaled.height, geometry.max_edge
            ),
            crop: format!("x={} y={} {}x{}", crop.x, crop.y, crop.w, crop.h),
        },
    );
}

#[derive(Resource)]
struct DemoGeometry {
    width: u32,
    height: u32,
    max_edge: u32,
}

impl Default for DemoGeometry {
    fn default() -> Self {
        Self {
            width: 1920,
            height: 1080,
            max_edge: 800,
        }
    }
}

#[ui_state(Default, Eq)]
struct CaptureDemoUiState {
    status: String,
    source: String,
    downscaled: String,
    crop: String,
}

#[ui_event(Eq)]
struct AdjustTargetEvent {
    width: u32,
    height: u32,
    max_edge: u32,
}
