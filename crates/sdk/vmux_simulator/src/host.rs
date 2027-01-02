use std::marker::PhantomData;
use std::sync::atomic::Ordering;

use attachment::{AttachmentFailed, AttachmentSet, Attempt, NativePaths, Phase};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::{IoTaskPool, TaskPoolBuilder};
pub use core_simulator::CoreSimulatorKeyboard;
pub use device::{Axe, Device};
pub(crate) use input::{HidPrimitive, HidRequest};
pub use media::{
    ConsoleLogsToolRequest, RecordVideoRequest, UiConfigToolRequest, VisualDiffToolRequest,
};
use stream::StreamServer;
use vmux_ecs::{
    EntityTarget, FrameSchedulePlugin, FrameSet, OperationState, PageHydration,
    PageHydrationCompleted, PageHydrationSet, PageHydrationState, PageMetadata, PipelinePlugin,
    Selected,
};
use vmux_job::JobSet;

use crate::{ClipboardOperation, HardwareButton, Route, Session, Snapshot};

mod attachment;
#[cfg(feature = "tool")]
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
#[cfg(feature = "tool")]
mod tool;

#[derive(Clone, Debug)]
pub struct SimulatorPlugin {
    pub runtime: bool,
    pub tools: bool,
    pub stream_origin: Option<String>,
}

impl Default for SimulatorPlugin {
    fn default() -> Self {
        Self {
            runtime: true,
            tools: cfg!(feature = "tool"),
            stream_origin: None,
        }
    }
}

impl Plugin for SimulatorPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(feature = "tool")]
        if self.tools {
            app.add_plugins(tool::SimulatorToolPlugin);
        }
        if !self.runtime {
            return;
        }
        IoTaskPool::get_or_init(|| {
            TaskPoolBuilder::new()
                .num_threads(2)
                .thread_name("Simulator I/O".into())
                .build()
        });
        let world = app.world_mut();
        if let Some(mut existing) = world.query::<&mut StreamOrigin>().iter_mut(world).next() {
            existing.0 = self.stream_origin.clone();
        } else {
            world.spawn((
                Name::new("Simulator stream origin"),
                StreamOrigin(self.stream_origin.clone()),
            ));
        }
        app.add_plugins((FrameSchedulePlugin, PipelinePlugin))
            .add_message::<PageHydrationCompleted<SimulatorPlugin>>()
            .add_message::<HardwareButtonRequest>()
            .add_message::<ClipboardRequest>()
            .add_message::<SoftwareKeyboardRequest>()
            .add_message::<TapRequest>()
            .add_message::<SwipeRequest>()
            .add_message::<TypeTextRequest>()
            .add_message::<KeyPressRequest>()
            .add_message::<ButtonPressRequest>()
            .add_message::<ControlResponse>()
            .add_message::<ScreenshotRequest>()
            .add_message::<ScreenshotResponse>()
            .add_plugins(attachment::AttachmentPlugin)
            .configure_sets(Update, PageHydrationSet::Complete.before(AttachmentSet))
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
            .add_systems(
                Update,
                (
                    complete_hydration
                        .in_set(PageHydrationSet::Hydrate)
                        .after(attachment::NativePathsInitSet),
                    sync_session_metadata.before(AttachmentSet),
                    canonicalize_url
                        .after(AttachmentSet)
                        .run_if(any_with_component::<Session>),
                    project
                        .after(AttachmentSet)
                        .after(JobSet::Apply)
                        .in_set(FrameSet::Reconcile)
                        .run_if(any_with_component::<Session>),
                    sync_stream_activity
                        .after(AttachmentSet)
                        .after(SimulatorFocusSet)
                        .run_if(any_with_component::<StreamServer>),
                ),
            )
            .add_plugins(media::SimulatorMediaPlugin)
            .add_plugins(input::SimulatorInputPlugin);

        #[cfg(feature = "tool")]
        app.add_plugins(bridge::SimulatorQueryBridgePlugin);

        if crate::platform::SUPPORTS_CORE_SIMULATOR {
            app.add_plugins(core_simulator::CoreSimulatorPlugin);
        }
    }
}

#[derive(Component, Clone, Default)]
pub(super) struct StreamOrigin(pub(super) Option<String>);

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
pub struct ClipboardRequest {
    pub view: Option<Entity>,
    pub operation: ClipboardOperation,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SoftwareKeyboardRequest {
    pub view: Option<Entity>,
}

#[derive(Message, Clone, Copy)]
pub struct TapRequest {
    pub request_id: [u8; 16],
    pub x: u32,
    pub y: u32,
}

#[derive(Message, Clone, Copy)]
pub struct SwipeRequest {
    pub request_id: [u8; 16],
    pub start_x: u32,
    pub start_y: u32,
    pub end_x: u32,
    pub end_y: u32,
    pub duration_ms: u32,
}

#[derive(Message, Clone)]
pub struct TypeTextRequest {
    pub request_id: [u8; 16],
    pub text: String,
}

#[derive(Message, Clone, Copy)]
pub struct KeyPressRequest {
    pub request_id: [u8; 16],
    pub keycode: u8,
}

#[derive(Message, Clone, Copy)]
pub struct ButtonPressRequest {
    pub request_id: [u8; 16],
    pub button: HardwareButton,
}

#[derive(Message, Clone)]
pub struct ControlResponse {
    pub request_id: [u8; 16],
    pub result: Result<String, String>,
}

#[derive(Message, Clone)]
pub struct ScreenshotRequest {
    pub request_id: [u8; 16],
}

#[derive(Clone)]
pub struct Screenshot {
    pub path: String,
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

#[derive(Message, Clone)]
pub struct ScreenshotResponse {
    pub request_id: [u8; 16],
    pub result: Result<Screenshot, String>,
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
    If(mut hydration): If<Single<&mut PageHydration<SimulatorPlugin>>>,
    paths: Query<(), With<NativePaths>>,
    sessions: Query<(), With<Session>>,
    mut completed: MessageWriter<PageHydrationCompleted<SimulatorPlugin>>,
) {
    match hydration.state {
        PageHydrationState::Dormant if !sessions.is_empty() && !paths.is_empty() => {
            hydration.state = PageHydrationState::Active;
        }
        PageHydrationState::Hydrating if !paths.is_empty() => {
            completed.write(PageHydrationCompleted {
                marker: PhantomData,
            });
        }
        _ => {}
    }
}

fn sync_session_metadata(
    mut views: Populated<
        (&PageMetadata, &mut Session),
        Or<(Added<Session>, Changed<PageMetadata>)>,
    >,
) {
    for (metadata, mut session) in &mut views {
        if let Ok(route) = Route::try_from(metadata.url.as_str())
            && session.route != route
        {
            session.route = route;
        }
        let wants_logs = metadata.url.split_once('?').is_some_and(|(_, query)| {
            query
                .split('#')
                .next()
                .unwrap_or(query)
                .split('&')
                .any(|pair| matches!(pair, "logs=1" | "logs=true"))
        });
        if wants_logs && !session.open_logs {
            session.open_logs = true;
        }
    }
}

fn canonicalize_url(
    If(origin): If<Single<&StreamOrigin>>,
    views: Populated<(Entity, &PageMetadata, Option<&ChildOf>, &Device), With<Session>>,
    mut commands: Commands,
) {
    let Some(root) = origin.0.as_deref() else {
        return;
    };
    let root = root.trim_end_matches('/');
    for (entity, meta, child_of, device) in &views {
        let Some(version) = device.version.as_ref() else {
            continue;
        };
        let path = String::from(&Route {
            version: Some(version.clone()),
            device_name: Some(device.name.clone()),
        });
        let canonical_url = format!("{root}{path}");
        if meta.url != canonical_url {
            let mut canonical = meta.clone();
            canonical.url = canonical_url;
            commands.entity(entity).insert(canonical.clone());
            if let Some(child_of) = child_of {
                commands.entity(child_of.parent()).insert(canonical);
            }
        }
    }
}

fn project(
    mut views: Populated<
        (
            Entity,
            &mut Snapshot,
            Option<&EntityTarget<Attempt>>,
            Option<&AttachmentFailed>,
        ),
        With<Session>,
    >,
    attachments: Query<(&StreamServer, &Device)>,
    media_states: Query<(
        Has<media::SimulatorRecordingState>,
        Option<&media::SimulatorVisualDiffState>,
        Option<&media::SimulatorConsoleLogsState>,
    )>,
    phases: Query<(&Phase, &OperationState)>,
) {
    for (entity, mut snapshot, starting, failed) in &mut views {
        let (recording, diff_state, logs_state) =
            media_states.get(entity).ok().unwrap_or((false, None, None));
        let payload = match attachments.get(entity) {
            Ok((server, device)) => Snapshot {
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
            Err(_) => Snapshot {
                status: if failed.is_some() {
                    "errored".to_string()
                } else if let Some((phase, _)) = starting
                    .and_then(|target| phases.get(Entity::from(*target)).ok())
                    .filter(|(_, state)| {
                        matches!(state, OperationState::Pending | OperationState::Running)
                    })
                {
                    <&'static str>::from(*phase).to_string()
                } else {
                    "waiting".to_string()
                },
                error: failed.map(|failed| failed.0.clone()).unwrap_or_default(),
                logs_open: logs_state.is_some_and(|state| state.open),
                logs_filter: logs_state
                    .map(|state| state.filter.clone())
                    .unwrap_or_default(),
                console_logs: logs_state
                    .map(|state| state.lines.clone())
                    .unwrap_or_default(),
                ..Default::default()
            },
        };
        if *snapshot != payload {
            *snapshot = payload;
        }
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
