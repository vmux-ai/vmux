use std::collections::VecDeque;
use std::env;
use std::path::PathBuf;
use std::process::Output;
use std::task::Waker;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::common_conditions::not;
use bevy_tasks::{IoTaskPool, Task};
use provision::AttachmentProvisionPlugin;
use session::AttachmentSessionPlugin;
use vmux_ecs::{
    AsyncRuntimePlugin, EntityTarget, JobWake, OperationBundle, OperationCompleted,
    OperationRetained, OperationState, OperationTarget, PageHydration, PageHydrationSet,
    PageHydrationState, TaskPoll,
};

use super::device::{Axe, Device};
use super::input::{DeviceTouchSession, HidBroker, SimulatorClipboard, SimulatorKeyboard};
use super::stream::StreamServer;
use super::{DevicePixels, DevicePoints};
use crate::{IosVersion, Route, Session, SimulatorPlugin, Snapshot};

mod provision;
mod session;
#[cfg(test)]
mod tests;

pub(super) struct AttachmentPlugin;

impl Plugin for AttachmentPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(AsyncRuntimePlugin::default())
            .configure_sets(
                Update,
                (AdmitSet, ProvisionSet, SessionSet, RetireSet)
                    .chain()
                    .in_set(AttachmentSet),
            )
            .add_plugins((AttachmentProvisionPlugin, AttachmentSessionPlugin))
            .add_systems(
                Update,
                (initialize, ApplyDeferred)
                    .chain()
                    .in_set(NativePathsInitSet)
                    .in_set(PageHydrationSet::Hydrate)
                    .before(AttachmentSet)
                    .run_if(not(any_with_component::<NativePaths>)),
            )
            .add_systems(
                Update,
                (
                    poll::<Probe>,
                    poll::<Booted>,
                    poll::<Available>,
                    poll::<Boot>,
                    poll::<BootReady>,
                    poll::<Points>,
                    poll::<Pixels>,
                    poll::<HidBroker>,
                    poll::<SimulatorClipboard>,
                    poll::<SimulatorKeyboard>,
                    poll::<StreamServer>,
                )
                    .before(AttachmentSet),
            )
            .add_systems(Update, (admit, cancel).chain().in_set(AdmitSet))
            .add_systems(Update, retire.in_set(RetireSet));
    }
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct AdmitSet;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct ProvisionSet;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct SessionSet;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct RetireSet;

fn retire(
    operations: Populated<
        (
            Entity,
            &OperationState,
            Option<&OperationTarget>,
            Option<&Failure>,
        ),
        (With<Attempt>, Without<Busy>),
    >,
    views: Query<&EntityTarget<Attempt>>,
    children: Query<(Entity, &ChildOf), With<Reported>>,
    mut commands: Commands,
) {
    for (entity, state, target, failure) in &operations {
        if failure.is_none() && matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        if let Some(target) = target
            && views
                .get(target.entity())
                .is_ok_and(|target| Entity::from(*target) == entity)
        {
            let mut view = commands.entity(target.entity());
            view.remove::<EntityTarget<Attempt>>();
            if let Some(failure) = failure
                && *state != OperationState::Canceled
            {
                view.insert(AttachmentFailed(failure.0.clone()));
            }
        }
        if let Some(failure) = failure {
            tracing::error!("could not attach an iOS Simulator: {}", failure.0);
            commands.trigger(OperationCompleted {
                entity,
                result: Err(failure.0.clone()),
            });
        }
        commands.entity(entity).remove::<(
            Attempt,
            AttemptAxe,
            AttemptDevice,
            Candidates,
            Phase,
            AttachedRoute,
            Failure,
        )>();
        commands.entity(entity).remove::<(
            Probe,
            Booted,
            Available,
            Boot,
            BootReady,
            Points,
            Pixels,
            HidBroker,
            SimulatorClipboard,
            SimulatorKeyboard,
            StreamServer,
        )>();
        commands.entity(entity).remove::<Selecting>();
        for (child, parent) in &children {
            if parent.parent() == entity {
                commands.entity(child).despawn();
            }
        }
        commands.entity(entity).remove::<OperationRetained>();
    }
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct AttachmentSet;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct NativePathsInitSet;

#[derive(Component)]
#[require(Phase)]
pub(super) struct Attempt;

#[derive(Component, Clone, PartialEq, Eq)]
pub(super) struct AttachedRoute(pub(super) Route);

#[derive(Component)]
pub(super) struct AttachmentFailed(pub(super) String);

#[derive(Component, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Phase {
    #[default]
    Locating,
    Booted,
    Available,
    Booting,
    BootReady,
    Points,
    Pixels,
    Hid,
    Clipboard,
    Keyboard,
    Stream,
    Complete,
}

impl From<Phase> for &'static str {
    fn from(phase: Phase) -> Self {
        match phase {
            Phase::Locating => "locating",
            Phase::Booted | Phase::Available | Phase::Booting | Phase::BootReady => "booting",
            Phase::Points | Phase::Pixels | Phase::Hid | Phase::Clipboard | Phase::Keyboard => {
                "connecting"
            }
            Phase::Stream | Phase::Complete => "streaming",
        }
    }
}

#[derive(Component)]
pub(super) struct NativePaths {
    executable: Option<PathBuf>,
    xcrun: PathBuf,
    axe: Option<PathBuf>,
}

fn initialize(
    hydration: Query<&PageHydration<SimulatorPlugin>>,
    sessions: Query<(), With<Session>>,
    mut commands: Commands,
) {
    let dormant = hydration
        .single()
        .is_ok_and(|state| state.state == PageHydrationState::Dormant);
    if dormant && sessions.is_empty() {
        return;
    }
    commands.spawn((
        Name::new("Simulator native paths"),
        NativePaths {
            executable: env::current_exe().ok(),
            xcrun: PathBuf::from("xcrun"),
            axe: None,
        },
    ));
}

#[derive(Component)]
struct AttemptAxe {
    path: PathBuf,
}

#[derive(Component, Clone)]
struct AttemptDevice {
    udid: String,
    name: String,
    version: Option<IosVersion>,
}

impl From<&AttemptDevice> for Device {
    fn from(device: &AttemptDevice) -> Self {
        Self {
            udid: device.udid.clone(),
            name: device.name.clone(),
            version: device.version.clone(),
        }
    }
}

#[derive(Component)]
struct Candidates(VecDeque<PathBuf>);

#[derive(Component)]
struct Busy;

#[derive(Component)]
struct Failure(String);

#[derive(Component)]
struct Selecting;

#[derive(Component)]
struct Reported(bool);

#[derive(Component)]
struct NativeTask<T: Component>(Task<Result<T, String>>);

impl<T: Component, F: Future<Output = Result<T, String>> + Send + 'static> From<(F, Option<Waker>)>
    for NativeTask<T>
{
    fn from((work, wake): (F, Option<Waker>)) -> Self {
        Self(IoTaskPool::get().spawn(async move {
            let output = work.await;
            if let Some(wake) = wake {
                wake.wake();
            }
            output
        }))
    }
}

#[derive(Component)]
struct Probe {
    path: PathBuf,
    output: Result<Output, String>,
}

#[derive(Component)]
struct Booted(Result<Output, String>);

#[derive(Component)]
struct Available(Result<Output, String>);

#[derive(Component)]
struct Boot(Result<Output, String>);

#[derive(Component)]
struct BootReady(Result<Output, String>);

#[derive(Component)]
struct Points(Option<(f32, f32)>);

#[derive(Component)]
struct Pixels(Option<(u32, u32)>);

fn admit(
    mut views: Populated<(
        Entity,
        &Session,
        &mut Snapshot,
        Option<&AttachedRoute>,
        Option<&Device>,
        Option<&EntityTarget<Attempt>>,
        Has<AttachmentFailed>,
    )>,
    If(paths): If<Single<&NativePaths>>,
    mut commands: Commands,
) {
    for (view, session, mut snapshot, attached, device, pending, failed) in &mut views {
        let route = &session.route;
        let matches = attached.is_some_and(|current| &current.0 == route)
            || device.is_some_and(|device| {
                route.version.as_ref().is_none_or(|version| {
                    device.version.as_ref() == Some(version)
                        && route
                            .device_name
                            .as_deref()
                            .is_none_or(|name| name == device.name)
                })
            });
        if matches && (pending.is_some() || failed || device.is_some()) {
            continue;
        }
        if let Some(pending) = pending {
            commands
                .entity(Entity::from(*pending))
                .insert(OperationState::Canceled);
            continue;
        }
        *snapshot = Snapshot::default();
        commands.entity(view).remove::<(
            EntityTarget<Attempt>,
            AttachmentFailed,
            Axe,
            HidBroker,
            SimulatorClipboard,
            SimulatorKeyboard,
            Device,
            DevicePoints,
            DevicePixels,
            StreamServer,
            DeviceTouchSession,
            super::media::SimulatorRecordingState,
            super::media::SimulatorVisualDiffState,
            super::media::SimulatorConsoleLogsState,
        )>();
        let mut candidates = VecDeque::new();
        if let Some(path) = &paths.axe {
            candidates.push_back(path.clone());
        } else {
            candidates.push_back(PathBuf::from(Axe::BIN));
            for directory in Vec::<PathBuf>::from(vmux_path::ExecutableSearchPaths) {
                candidates.push_back(directory.join(Axe::BIN));
            }
            if let Some(contents) = paths
                .executable
                .as_ref()
                .and_then(|path| path.parent())
                .and_then(|path| path.parent())
            {
                candidates.push_back(contents.join("Resources/axe/axe"));
            }
        }
        let operation = commands
            .spawn((
                OperationBundle::named("simulator.attach").running(),
                OperationTarget::new(view),
                OperationRetained,
                Attempt,
                AttachedRoute(route.clone()),
                Candidates(candidates),
            ))
            .id();
        commands.entity(view).insert((
            EntityTarget::<Attempt>::new(operation),
            AttachedRoute(route.clone()),
        ));
    }
}

fn cancel(
    operations: Populated<
        (
            Entity,
            Option<&OperationTarget>,
            &AttachedRoute,
            &OperationState,
        ),
        With<Attempt>,
    >,
    views: Query<(&Session, &EntityTarget<Attempt>)>,
    mut commands: Commands,
) {
    for (entity, target, route, state) in &operations {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let current = target.and_then(|target| views.get(target.entity()).ok());
        if current.is_none_or(|(session, target)| {
            Entity::from(*target) != entity || session.route != route.0
        }) {
            commands.entity(entity).insert(OperationState::Canceled);
        }
    }
}

fn poll<T: Component>(
    mut tasks: Populated<(Entity, &mut NativeTask<T>, &OperationState), With<Attempt>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let poll = TaskPoll(wake.as_deref());
    for (entity, mut task, state) in &mut tasks {
        let Some(output) = poll.poll(&mut task.0) else {
            continue;
        };
        commands.entity(entity).remove::<(NativeTask<T>, Busy)>();
        if matches!(state, OperationState::Pending | OperationState::Running) {
            match output {
                Ok(output) => {
                    commands.entity(entity).insert(output);
                }
                Err(error) => {
                    commands.entity(entity).insert(Failure(error));
                }
            }
        }
    }
}
