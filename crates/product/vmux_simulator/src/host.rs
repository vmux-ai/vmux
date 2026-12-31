use std::marker::PhantomData;
use std::sync::atomic::Ordering;

use crate::SimulatorPlugin;
use crate::event::{HardwareButton, SimulatorClipboardOperation, SimulatorUiState};
use crate::platform::{PlatformSimulatorUiPlugin, SUPPORTS_CORE_SIMULATOR};
use crate::url::SimulatorRoute;
use attachment::{AttachmentFailed, AttachmentSet, Attempt, NativePaths, Phase};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::prelude::{Commands, Query};
pub use core_simulator::CoreSimulatorKeyboardHelper;
pub use device::{Axe, SimulatorDevice};
pub(crate) use input::{HidPrimitive, HidRequest};
use stream::StreamServer;
pub use tool::SimulatorToolPlugin;
use vmux_contract::ComputeFocusSet;
use vmux_contract::layout::stack::FocusedStack;
use vmux_ecs::page::{HostedPage, PageHydrationPlugin, PageManifestPlugin, PageReady};
use vmux_ecs::{
    EntityTarget, PageHydration, PageHydrationCompleted, PageHydrationSet, PageHydrationState,
    PageMetadata, PipelinePlugin, Selected, UiState, UiStatePlugin, UiStateWrite,
};
use vmux_tool::ToolQueryPlugin;
use vmux_transport::ServiceRequest;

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
#[cfg(test)]
mod tests;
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
        app.add_plugins(PlatformSimulatorUiPlugin)
            .add_plugins(
                PageManifestPlugin::new(Self::manifest())
                    .hosted(HostedPage::subtree(Self::url(), Self::manifest().title)),
            )
            .add_plugins(PageHydrationPlugin::<SimulatorPlugin>::from((
                Self::url(),
                true,
            )))
            .add_plugins(PipelinePlugin)
            .add_plugins(UiStatePlugin::<SimulatorUiState>::default())
            .add_plugins(SimulatorToolPlugin)
            .add_plugins(attachment::AttachmentPlugin)
            .configure_sets(Update, PageHydrationSet::Complete.before(AttachmentSet))
            .add_systems(
                Update,
                complete_hydration
                    .in_set(PageHydrationSet::Hydrate)
                    .after(attachment::NativePathsInitSet),
            )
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
            .add_message::<SoftwareKeyboardRequest>()
            .add_message::<SimulatorTapRequest>()
            .add_message::<SimulatorSwipeRequest>()
            .add_message::<SimulatorTypeTextRequest>()
            .add_message::<SimulatorKeyPressRequest>()
            .add_message::<SimulatorButtonPressRequest>()
            .add_message::<SimulatorControlResponse>()
            .add_message::<SimulatorScreenshotRequest>()
            .add_message::<SimulatorScreenshotResponse>()
            .add_plugins((
                ToolQueryPlugin::<AgentSimulatorScreenshot>::default(),
                ToolQueryPlugin::<AgentSimulatorTap>::default(),
                ToolQueryPlugin::<AgentSimulatorSwipe>::default(),
                ToolQueryPlugin::<AgentSimulatorTypeText>::default(),
                ToolQueryPlugin::<AgentSimulatorKeyPress>::default(),
                ToolQueryPlugin::<AgentSimulatorButtonPress>::default(),
                ToolQueryPlugin::<AgentSimulatorRecordVideo>::default(),
                ToolQueryPlugin::<AgentSimulatorVisualDiff>::default(),
                ToolQueryPlugin::<AgentSimulatorConsoleLogs>::default(),
                ToolQueryPlugin::<AgentSimulatorUiConfig>::default(),
            ))
            .add_systems(
                PreUpdate,
                (sync_active_view, ApplyDeferred)
                    .chain()
                    .in_set(SimulatorFocusSet)
                    .run_if(
                        any_with_component::<PageReady>
                            .or_else(any_with_component::<Selected<SimulatorPlugin>>),
                    ),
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
                    .after(ComputeFocusSet)
                    .run_if(
                        any_with_component::<PageReady>
                            .or_else(any_with_component::<Selected<SimulatorPlugin>>),
                    ),
            )
            .add_systems(
                Update,
                sync_stream_activity
                    .after(AttachmentSet)
                    .after(sync_active_view)
                    .run_if(any_with_component::<StreamServer>),
            )
            .add_plugins(bridge::SimulatorQueryBridgePlugin)
            .add_plugins(media::SimulatorMediaPlugin)
            .add_plugins(input::SimulatorInputPlugin);

        if SUPPORTS_CORE_SIMULATOR {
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
pub struct SoftwareKeyboardRequest {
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
pub(super) struct DevicePoints(pub(super) f32, pub(super) f32);

#[derive(Component)]
struct DevicePixels(u32, u32);

fn complete_hydration(
    hydration: Single<&PageHydration<SimulatorPlugin>>,
    paths: Query<(), With<NativePaths>>,
    mut completed: MessageWriter<PageHydrationCompleted<SimulatorPlugin>>,
) {
    if hydration.state == PageHydrationState::Hydrating && !paths.is_empty() {
        completed.write(PageHydrationCompleted {
            marker: PhantomData,
        });
    }
}

fn sync_active_view(
    focus: FocusedStack,
    children: Query<&Children>,
    pages: Query<&PageMetadata, With<PageReady>>,
    active: Query<Entity, With<Selected<SimulatorPlugin>>>,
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
            commands
                .entity(entity)
                .remove::<Selected<SimulatorPlugin>>();
        }
    }
    if let Some(entity) = target.filter(|_| !target_active) {
        commands
            .entity(entity)
            .insert(Selected::<SimulatorPlugin>::default());
    }
}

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
                    .and_then(|target| phases.get(Entity::from(*target)).ok())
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
            && let Some(canonical_url) = device.version.as_ref().map(|version| {
                String::from(&SimulatorRoute {
                    version: Some(version.clone()),
                    device_name: Some(device.name.clone()),
                })
            })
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
    streams: Query<(&StreamServer, Has<Selected<SimulatorPlugin>>), Without<Attempt>>,
) {
    for (stream, active) in &streams {
        if stream.active.swap(active, Ordering::AcqRel) == active {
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

pub(super) struct ViewSelector(pub(super) Option<Entity>);

impl<I: Iterator<Item = Entity>> From<(Option<Entity>, I)> for ViewSelector {
    fn from((active, candidates): (Option<Entity>, I)) -> Self {
        let mut first = None;
        for entity in candidates {
            if active == Some(entity) {
                return Self(Some(entity));
            }
            if first.is_none() {
                first = Some(entity);
            }
        }
        Self(first)
    }
}

impl<I: Iterator<Item = Entity>> From<(ViewSelector, I)> for ViewSelector {
    fn from((selector, candidates): (ViewSelector, I)) -> Self {
        Self::from((selector.0, candidates))
    }
}
