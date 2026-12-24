use crate::SimulatorPlugin;
use crate::event::{HardwareButton, SimulatorClipboardOperation, SimulatorUiState};
use crate::platform::{Host, SimulatorPlatform};
use crate::url::SimulatorRoute;
use attachment::{AttachmentFailed, AttachmentSet, Attempt, Phase};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::prelude::{Commands, Query};
use device::PngHeader;
pub use device::{Axe, SimulatorDevice};
pub(crate) use input::{HidPrimitive, HidRequest};
use stream::StreamServer;
pub use tool::SimulatorToolPlugin;
use vmux_ecs::page::{HostedPage, PageReady};
use vmux_ecs::service::ServiceRequest;
use vmux_ecs::{EntityTarget, PageMetadata, PipelinePlugin};
use vmux_ecs::{UiState, UiStatePlugin, UiStateWrite};
use vmux_layout::stack::{ComputeFocusSet, FocusedStack};
use vmux_tool::ToolQueryAppExt;

mod attachment;
mod bridge;
mod core_simulator;
mod device;
mod input;
mod media;
mod media_jobs;
mod media_logs;
mod media_tools;
mod stream;
mod tool;

#[vmux_api::contract(Copy, Eq)]
pub enum SimulatorButton {
    Home,
    Lock,
    Siri,
}

#[vmux_api::agent(Copy, Eq)]
struct AgentSimulatorTap {
    x: u32,
    y: u32,
}

#[vmux_api::agent(Copy, Eq)]
struct AgentSimulatorSwipe {
    start_x: u32,
    start_y: u32,
    end_x: u32,
    end_y: u32,
    duration_ms: u32,
}

#[vmux_api::agent(Eq)]
struct AgentSimulatorTypeText {
    text: String,
}

#[vmux_api::agent(Copy, Eq)]
struct AgentSimulatorKeyPress {
    keycode: u8,
}

#[vmux_api::agent(Copy, Eq)]
struct AgentSimulatorButtonPress {
    button: SimulatorButton,
}

#[vmux_api::agent(Copy, Eq)]
struct AgentSimulatorScreenshot;

#[vmux_api::agent(Eq)]
struct AgentSimulatorRecordVideo {
    start: bool,
    output: Option<String>,
}

#[vmux_api::agent(Eq)]
struct AgentSimulatorVisualDiff {
    baseline: String,
    current: Option<String>,
    diff_output: Option<String>,
}

#[vmux_api::agent(Eq)]
struct AgentSimulatorConsoleLogs {
    seconds: u32,
    filter: Option<String>,
    limit: u32,
}

#[vmux_api::agent(Eq)]
struct AgentSimulatorUiConfig {
    appearance: Option<String>,
    content_size: Option<String>,
}

impl Plugin for SimulatorPlugin {
    fn build(&self, app: &mut App) {
        Host::register_ui(app);
        app.add_plugins(
            vmux_ecs::page::PageManifestPlugin::new(Self::manifest())
                .hosted(HostedPage::subtree(Self::url(), Self::manifest().title)),
        )
        .add_plugins(PipelinePlugin)
        .add_plugins(UiStatePlugin::<SimulatorUiState>::default())
        .add_plugins(SimulatorToolPlugin)
        .add_plugins(attachment::AttachmentPlugin)
        .configure_sets(
            PostUpdate,
            (
                SimulatorQueryRouteSet,
                SimulatorToolHandleSet,
                SimulatorResponseForwardSet,
            )
                .chain(),
        )
        .configure_sets(PostUpdate, SimulatorInputSet.in_set(SimulatorToolHandleSet))
        .add_message::<HardwareButtonRequest>()
        .add_message::<SimulatorClipboardRequest>()
        .add_message::<SimulatorSoftwareKeyboardRequest>()
        .add_message::<SimulatorTapRequest>()
        .add_message::<SimulatorSwipeRequest>()
        .add_message::<SimulatorTypeTextRequest>()
        .add_message::<SimulatorKeyPressRequest>()
        .add_message::<SimulatorButtonPressRequest>()
        .add_message::<SimulatorControlResponse>()
        .add_message::<SimulatorScreenshotRequest>()
        .add_message::<SimulatorScreenshotResponse>()
        .add_tool_query::<AgentSimulatorScreenshot>()
        .add_tool_query::<AgentSimulatorTap>()
        .add_tool_query::<AgentSimulatorSwipe>()
        .add_tool_query::<AgentSimulatorTypeText>()
        .add_tool_query::<AgentSimulatorKeyPress>()
        .add_tool_query::<AgentSimulatorButtonPress>()
        .add_tool_query::<AgentSimulatorRecordVideo>()
        .add_tool_query::<AgentSimulatorVisualDiff>()
        .add_tool_query::<AgentSimulatorConsoleLogs>()
        .add_tool_query::<AgentSimulatorUiConfig>()
        .add_systems(
            PreUpdate,
            (sync_active_view, ApplyDeferred)
                .chain()
                .in_set(SimulatorFocusSet),
        )
        .add_message::<ServiceRequest>()
        .add_systems(
            Update,
            announce
                .after(AttachmentSet)
                .run_if(any_with_component::<PageReady>),
        )
        .add_systems(
            Update,
            (sync_active_view, ApplyDeferred)
                .chain()
                .after(ComputeFocusSet),
        )
        .add_systems(
            Update,
            sync_stream_activity
                .after(AttachmentSet)
                .after(sync_active_view)
                .run_if(any_with_component::<StreamServer>),
        )
        .add_systems(
            PostUpdate,
            handle_screenshot_requests
                .in_set(SimulatorToolHandleSet)
                .run_if(on_message::<SimulatorScreenshotRequest>),
        )
        .add_plugins(bridge::SimulatorQueryBridgePlugin)
        .add_plugins(media::SimulatorMediaPlugin)
        .add_plugins(input::SimulatorInputPlugin);

        if Host::supports_core_simulator() {
            app.add_plugins(core_simulator::CoreSimulatorPlugin);
        }
    }
}

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct SimulatorQueryRouteSet;

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct SimulatorToolHandleSet;

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct SimulatorResponseForwardSet;

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct HardwareButtonRequest {
    pub view: Option<Entity>,
    pub button: HardwareButton,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SimulatorClipboardRequest {
    pub view: Option<Entity>,
    pub operation: SimulatorClipboardOperation,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SimulatorSoftwareKeyboardRequest {
    pub view: Option<Entity>,
}

#[derive(Message, Clone, Copy)]
pub struct SimulatorTapRequest {
    pub request_id: [u8; 16],
    pub x: u32,
    pub y: u32,
}

#[derive(Message, Clone, Copy)]
pub struct SimulatorSwipeRequest {
    pub request_id: [u8; 16],
    pub start_x: u32,
    pub start_y: u32,
    pub end_x: u32,
    pub end_y: u32,
    pub duration_ms: u32,
}

#[derive(Message, Clone)]
pub struct SimulatorTypeTextRequest {
    pub request_id: [u8; 16],
    pub text: String,
}

#[derive(Message, Clone, Copy)]
pub struct SimulatorKeyPressRequest {
    pub request_id: [u8; 16],
    pub keycode: u8,
}

#[derive(Message, Clone, Copy)]
pub struct SimulatorButtonPressRequest {
    pub request_id: [u8; 16],
    pub button: SimulatorButton,
}

#[derive(Message, Clone)]
pub struct SimulatorControlResponse {
    pub request_id: [u8; 16],
    pub result: Result<String, String>,
}

#[derive(Message, Clone)]
pub struct SimulatorScreenshotRequest {
    pub request_id: [u8; 16],
}

#[derive(Clone)]
pub struct SimulatorScreenshot {
    pub path: String,
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

#[derive(Message, Clone)]
pub struct SimulatorScreenshotResponse {
    pub request_id: [u8; 16],
    pub result: Result<SimulatorScreenshot, String>,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SimulatorFocusSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SimulatorInputSet;

#[derive(Component)]
struct DevicePoints(f32, f32);

#[derive(Component)]
struct DevicePixels(u32, u32);

#[derive(Component)]
struct ActiveSimulatorView;

fn sync_active_view(
    focus: FocusedStack,
    children: Query<&Children>,
    pages: Query<&PageMetadata, With<PageReady>>,
    active: Query<Entity, With<ActiveSimulatorView>>,
    mut commands: Commands,
) {
    let target = focus
        .as_deref()
        .and_then(|focus| focus.stack)
        .and_then(|stack| children.get(stack).ok())
        .and_then(|children| {
            children.iter().find(|entity| {
                pages
                    .get(*entity)
                    .is_ok_and(|metadata| SimulatorRoute::try_from(metadata.url.as_str()).is_ok())
            })
        });
    let mut target_active = false;
    for entity in &active {
        if Some(entity) == target {
            target_active = true;
        } else {
            commands.entity(entity).remove::<ActiveSimulatorView>();
        }
    }
    if let Some(entity) = target.filter(|_| !target_active) {
        commands.entity(entity).insert(ActiveSimulatorView);
    }
}

impl SimulatorPlugin {
    pub fn exit_helper_if_requested() {
        core_simulator::CoreSimulatorKeyboardHelper::exit_if_requested();
    }
}

#[expect(clippy::type_complexity)]
fn announce(
    views: Query<
        (
            Entity,
            &PageMetadata,
            Option<&ChildOf>,
            Option<&UiState<SimulatorUiState>>,
            Option<&EntityTarget<Attempt>>,
            Option<&AttachmentFailed>,
        ),
        With<PageReady>,
    >,
    attachments: Query<(&StreamServer, &SimulatorDevice)>,
    media_states: Query<(
        Has<media::SimulatorRecordingState>,
        Option<&media::SimulatorVisualDiffState>,
        Option<&media::SimulatorConsoleLogsState>,
    )>,
    phases: Query<(&Phase, &vmux_ecs::OperationState)>,
    mut commands: Commands,
) {
    for (entity, meta, child_of, announced, starting, failed) in views.iter() {
        if !meta.url.starts_with(SimulatorPlugin::url()) {
            continue;
        }
        let (recording, diff_state, logs_state) =
            media_states.get(entity).ok().unwrap_or((false, None, None));
        let payload = match attachments.get(entity) {
            Ok((server, device)) => SimulatorUiState {
                port: server.port,
                status: "ready".to_string(),
                error: String::new(),
                capability: server.capability.clone(),
                version: device
                    .version
                    .as_ref()
                    .map(ToString::to_string)
                    .unwrap_or_default(),
                device_name: device.name.clone(),
                frame_width: server.layout.width,
                frame_height: server.layout.height,
                frame_stride: server.layout.stride,
                recording,
                last_recording_path: diff_state
                    .map(|state| state.last_recording_path.clone())
                    .unwrap_or_default(),
                baseline_path: diff_state
                    .map(|state| state.baseline_path.clone())
                    .unwrap_or_default(),
                diff_ratio_bps: diff_state.and_then(|state| state.diff_ratio_bps),
                diff_image_path: diff_state
                    .map(|state| state.diff_image_path.clone())
                    .unwrap_or_default(),
                diff_status: diff_state
                    .map(|state| state.diff_status.clone())
                    .unwrap_or_default(),
                logs_open: logs_state.is_some_and(|state| state.open),
                logs_filter: logs_state
                    .map(|state| state.filter.clone())
                    .unwrap_or_default(),
                console_logs: logs_state
                    .map(|state| state.lines.clone())
                    .unwrap_or_default(),
            },
            Err(_) => SimulatorUiState {
                status: if failed.is_some() {
                    "errored".to_string()
                } else if let Some((phase, _)) = starting
                    .and_then(|target| phases.get(vmux_ecs::EntityTargetOps(*target).entity()).ok())
                    .filter(|(_, state)| {
                        matches!(
                            state,
                            vmux_ecs::OperationState::Pending | vmux_ecs::OperationState::Running
                        )
                    })
                {
                    <&'static str>::from(*phase).to_string()
                } else {
                    "waiting".to_string()
                },
                error: failed.map(|failed| failed.0.clone()).unwrap_or_default(),
                ..Default::default()
            },
        };
        if let Ok((_, device)) = attachments.get(entity)
            && let Some(canonical_url) = device
                .version
                .as_ref()
                .map(|version| SimulatorRoute::url(version, Some(&device.name)))
            && meta.url != canonical_url
        {
            let mut canonical = meta.clone();
            canonical.url = canonical_url;
            commands.entity(entity).insert(canonical.clone());
            if let Some(child_of) = child_of {
                commands.entity(child_of.parent()).insert(canonical);
            }
        }
        if announced.is_some_and(|announced| announced.retained.as_ref() == Some(&payload)) {
            continue;
        }
        commands.trigger(UiStateWrite::<SimulatorUiState>::from_event(
            entity, &payload,
        ));
    }
}

fn sync_stream_activity(
    streams: Query<(&StreamServer, Has<ActiveSimulatorView>), Without<Attempt>>,
) {
    for (stream, active) in &streams {
        if stream
            .active
            .swap(active, std::sync::atomic::Ordering::AcqRel)
            == active
        {
            continue;
        }
        let Some(mut slot) = stream.capture.as_ref().and_then(|c| c.lock().ok()) else {
            continue;
        };
        let Some(child) = slot.as_mut() else {
            continue;
        };
        if matches!(child.try_wait(), Ok(Some(_))) {
            *slot = None;
            continue;
        }
        if let Ok(pid) = i32::try_from(child.id()) {
            let signal = if active { libc::SIGCONT } else { libc::SIGSTOP };
            unsafe { libc::kill(pid, signal) };
        }
    }
}

fn handle_screenshot_requests(
    mut requests: MessageReader<SimulatorScreenshotRequest>,
    mut responses: MessageWriter<SimulatorScreenshotResponse>,
    active: Query<Entity, With<ActiveSimulatorView>>,
    attachments: Query<(Entity, &SimulatorDevice, &Axe), Without<Attempt>>,
) {
    let active = active.iter().next();
    for request in requests.read() {
        let result = match ViewSelector(active)
            .select(attachments.iter().map(|(entity, _, _)| entity))
        {
            Some(entity) => {
                let (_, device, axe) = attachments.get(entity).unwrap();
                let path = std::env::temp_dir().join(format!(
                    "vmux-simulator-{}-{:02x}{:02x}{:02x}{:02x}.png",
                    std::process::id(),
                    request.request_id[0],
                    request.request_id[1],
                    request.request_id[2],
                    request.request_id[3]
                ));
                (|| -> Result<SimulatorScreenshot, String> {
                    let output = std::process::Command::new(&axe.path)
                        .stdin(std::process::Stdio::null())
                        .args(["screenshot", "--udid", &device.udid, "--output"])
                        .arg(&path)
                        .output()
                        .map_err(|error| {
                            format!("could not capture simulator screenshot: {error}")
                        })?;
                    if !output.status.success() {
                        return Err(format!(
                            "could not capture simulator screenshot: {}",
                            String::from_utf8_lossy(&output.stderr).trim()
                        ));
                    }
                    let _ = std::fs::symlink_metadata(&path)
                        .map_err(|error| format!("could not read simulator screenshot: {error}"))?;
                    let png = vmux_path::BoundedFile::read_regular(
                        &path,
                        media_jobs::MAX_MEDIA_READ_BYTES,
                    )
                    .map_err(|error| format!("could not read simulator screenshot: {error}"))?;
                    let (width, height) = Option::<(u32, u32)>::from(PngHeader(&png))
                        .ok_or_else(|| "simulator screenshot is not a valid PNG".to_string())?;
                    Ok(SimulatorScreenshot {
                        path: path.to_string_lossy().into_owned(),
                        png,
                        width,
                        height,
                    })
                })()
            }
            None => Err("no iOS Simulator is attached".to_string()),
        };
        responses.write(SimulatorScreenshotResponse {
            request_id: request.request_id,
            result,
        });
    }
}

pub(super) struct ViewSelector(pub(super) Option<Entity>);

impl ViewSelector {
    pub(super) fn select(&self, candidates: impl Iterator<Item = Entity>) -> Option<Entity> {
        let mut first = None;
        for entity in candidates {
            if self.0 == Some(entity) {
                return Some(entity);
            }
            if first.is_none() {
                first = Some(entity);
            }
        }
        first
    }
}
