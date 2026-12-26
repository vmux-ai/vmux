use super::device::{Axe, SimulatorDevice};
use super::input::{DeviceTouchSession, HidBroker, SimulatorClipboard, SimulatorKeyboard};
use super::stream::StreamServer;
use super::{DevicePixels, DevicePoints};
use crate::event::SimulatorUiState;
use crate::url::{IosVersion, SimulatorRoute};
use bevy_app::prelude::*;
use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::common_conditions::not;
use bevy_tasks::{IoTaskPool, Task};
use provision::AttachmentProvisionPlugin;
use session::AttachmentSessionPlugin;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::process::Output;
use std::task::Waker;
use vmux_ecs::page::PageReady;
use vmux_ecs::{
    EntityTarget, JobWake, OperationBundle, OperationCompleted, OperationRetained, OperationState,
    OperationTarget, PageMetadata, TaskPoll, UiState,
};

mod provision;
mod session;
#[cfg(test)]
mod tests;

pub(super) struct AttachmentPlugin;

impl Plugin for AttachmentPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(vmux_ecs::TokioRuntimePlugin::default())
            .configure_sets(
                Update,
                (
                    AdmitSet,
                    ProvisionSet.run_if(any_with_component::<Attempt>),
                    SessionSet.run_if(any_with_component::<Attempt>),
                    RetireSet.run_if(any_with_component::<Attempt>),
                )
                    .chain()
                    .in_set(AttachmentSet),
            )
            .add_plugins((AttachmentProvisionPlugin, AttachmentSessionPlugin))
            .add_systems(
                Startup,
                initialize.run_if(not(any_with_component::<NativePaths>)),
            )
            .add_systems(
                Update,
                (
                    poll::<Probe>.run_if(any_with_component::<NativeTask<Probe>>),
                    poll::<Booted>.run_if(any_with_component::<NativeTask<Booted>>),
                    poll::<Available>.run_if(any_with_component::<NativeTask<Available>>),
                    poll::<Boot>.run_if(any_with_component::<NativeTask<Boot>>),
                    poll::<BootReady>.run_if(any_with_component::<NativeTask<BootReady>>),
                    poll::<Points>.run_if(any_with_component::<NativeTask<Points>>),
                    poll::<Pixels>.run_if(any_with_component::<NativeTask<Pixels>>),
                    poll::<HidBroker>.run_if(any_with_component::<NativeTask<HidBroker>>),
                    poll::<SimulatorClipboard>
                        .run_if(any_with_component::<NativeTask<SimulatorClipboard>>),
                    poll::<SimulatorKeyboard>
                        .run_if(any_with_component::<NativeTask<SimulatorKeyboard>>),
                    poll::<StreamServer>.run_if(any_with_component::<NativeTask<StreamServer>>),
                )
                    .before(AttachmentSet),
            )
            .add_systems(
                Update,
                (
                    admit.run_if(any_with_component::<PageReady>),
                    cancel.run_if(any_with_component::<Attempt>),
                )
                    .chain()
                    .in_set(AdmitSet),
            )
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

type Attaching = (With<Attempt>, Without<Busy>, Without<Failure>);

fn retire(
    operations: Query<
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
                .is_ok_and(|target| vmux_ecs::EntityTargetOps(*target).entity() == entity)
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

#[derive(Component)]
#[require(Phase)]
pub(super) struct Attempt;

#[derive(Component, Clone, PartialEq, Eq)]
pub(super) struct AttachedRoute(pub(super) SimulatorRoute);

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
struct NativePaths {
    executable: Option<PathBuf>,
    xcrun: PathBuf,
    axe: Option<PathBuf>,
}

fn initialize(mut commands: Commands) {
    commands.spawn((
        Name::new("Simulator native paths"),
        NativePaths {
            executable: std::env::current_exe().ok(),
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

impl From<&AttemptDevice> for SimulatorDevice {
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

impl<T: Component> NativeTask<T> {
    fn spawn(
        work: impl Future<Output = Result<T, String>> + Send + 'static,
        wake: Option<Waker>,
    ) -> Self {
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
    views: Query<
        (
            Entity,
            &PageMetadata,
            Option<&AttachedRoute>,
            Option<&SimulatorDevice>,
            Option<&EntityTarget<Attempt>>,
            Has<AttachmentFailed>,
        ),
        With<PageReady>,
    >,
    paths: Query<&NativePaths>,
    mut commands: Commands,
) {
    let Ok(paths) = paths.single() else {
        return;
    };
    for (view, metadata, attached, device, pending, failed) in &views {
        let Ok(route) = SimulatorRoute::try_from(metadata.url.as_str()) else {
            continue;
        };
        let matches = attached.is_some_and(|current| current.0 == route)
            || device.is_some_and(|device| {
                route.version().is_none_or(|version| {
                    device.version.as_ref() == Some(version)
                        && route.device_name().is_none_or(|name| name == device.name)
                })
            });
        if matches && (pending.is_some() || failed || device.is_some()) {
            continue;
        }
        if let Some(pending) = pending {
            commands
                .entity(vmux_ecs::EntityTargetOps(*pending).entity())
                .insert(OperationState::Canceled);
            continue;
        }
        commands.entity(view).remove::<(
            EntityTarget<Attempt>,
            AttachmentFailed,
            Axe,
            HidBroker,
            SimulatorClipboard,
            SimulatorKeyboard,
            SimulatorDevice,
            DevicePoints,
            DevicePixels,
            StreamServer,
            UiState<SimulatorUiState>,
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
            for directory in vmux_path::Executable::search_paths() {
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
                OperationBundle::try_new("simulator.attach")
                    .unwrap()
                    .running(),
                OperationTarget::new(view),
                OperationRetained,
                Attempt,
                AttachedRoute(route.clone()),
                Candidates(candidates),
            ))
            .id();
        commands.entity(view).insert((
            EntityTarget::<Attempt>::new(operation),
            AttachedRoute(route),
        ));
    }
}

fn cancel(
    operations: Query<
        (
            Entity,
            Option<&OperationTarget>,
            &AttachedRoute,
            &OperationState,
        ),
        With<Attempt>,
    >,
    views: Query<(&PageMetadata, &EntityTarget<Attempt>), With<PageReady>>,
    mut commands: Commands,
) {
    for (entity, target, route, state) in &operations {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let current = target.and_then(|target| views.get(target.entity()).ok());
        if current.is_none_or(|(metadata, target)| {
            vmux_ecs::EntityTargetOps(*target).entity() != entity
                || SimulatorRoute::try_from(metadata.url.as_str())
                    .ok()
                    .as_ref()
                    != Some(&route.0)
        }) {
            commands.entity(entity).insert(OperationState::Canceled);
        }
    }
}

fn poll<T: Component>(
    mut tasks: Query<(Entity, &mut NativeTask<T>, &OperationState), With<Attempt>>,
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
