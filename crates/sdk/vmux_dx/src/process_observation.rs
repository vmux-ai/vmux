use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::sync::Arc;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{Cwd, OperationState, Ready};
use vmux_job::{BlockingTaskFailed, BlockingTaskPlugin, BlockingTaskRunning, JobSet};

use crate::Attempt;
use crate::debug::jobs::Guard;
use crate::environment::Environment;
use crate::execution::Failure;
use crate::storage_runtime::jobs::ToolOutput;

mod lifecycle;
mod observe;

pub(crate) struct ProcessObservationPlugin;

impl bevy_app::Plugin for ProcessObservationPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            BlockingTaskPlugin::<ReadOutcome>::default(),
            lifecycle::LifecyclePlugin,
            observe::ObservePlugin,
        ))
        .configure_sets(
            Update,
            (Step::Prepare, Step::Observe, Step::Finalize)
                .chain()
                .in_set(Stage),
        )
        .configure_sets(
            Update,
            Stage.in_set(JobSet::Apply).after(crate::Stage::Execute),
        );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Stage;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Step {
    Prepare,
    Observe,
    Finalize,
}

#[derive(Component)]
#[require(Phase)]
pub(crate) struct Request {
    pub context: Entity,
    pub attempt: u64,
}

#[derive(SystemParam)]
pub(super) struct Scope<'w, 's> {
    owners: Owners<'w, 's>,
    states: Query<'w, 's, &'static OperationState>,
}

impl Scope<'_, '_> {
    pub(super) fn valid(&self, request: &Request, parent: &ChildOf) -> bool {
        let Ok((attempt, context)) = self.owners.get(parent.parent()) else {
            return false;
        };
        attempt.0 == request.attempt
            && context.parent() == request.context
            && self
                .states
                .get(request.context)
                .is_ok_and(|state| *state == OperationState::Running)
    }
}

#[derive(Component, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Phase {
    #[default]
    Processes,
    User,
    Opened,
}

#[derive(Component)]
pub(crate) struct Drained;

#[derive(Component)]
pub(super) struct Failed(pub(super) Failure);

#[derive(Component)]
pub(super) struct Owner(pub(super) Entity);

#[derive(Component)]
pub(super) struct Pid(pub(super) u32);

#[derive(Component)]
pub(super) struct Opened;

#[derive(Component)]
pub(super) struct User(pub(super) String);

#[derive(Component)]
pub(super) struct Submitted;

#[derive(Component)]
pub(super) struct SubmittedParent(pub(super) Entity);

#[derive(Component)]
pub(super) struct Received;

#[derive(Component)]
pub(super) struct ReadOutcome {
    pub(super) result: Result<Output, Failure>,
    pub(super) _guard: Arc<Guard>,
}

#[derive(Component, Clone)]
#[component(immutable)]
pub(super) struct Read {
    pub(super) environment: Environment,
    pub(super) directory: PathBuf,
    pub(super) program: OsString,
    pub(super) arguments: Vec<OsString>,
}

type Owners<'w, 's> = Query<'w, 's, (&'static Attempt, &'static ChildOf)>;
pub(super) type Incoming<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Request, &'static ChildOf),
    (Without<OperationState>, Without<Failed>),
>;
pub(super) type Requests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Request,
        &'static ChildOf,
        &'static mut Phase,
    ),
    (Without<Failed>, Without<Ready>),
>;
pub(super) type Results<'w, 's> =
    Query<'w, 's, (Entity, &'static Owner, &'static ToolOutput), With<Received>>;
pub(super) type Returned<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Owner,
        &'static ChildOf,
        &'static SubmittedParent,
        Option<&'static ReadOutcome>,
        Option<&'static BlockingTaskFailed<ReadOutcome>>,
    ),
    (
        Or<(With<ReadOutcome>, With<BlockingTaskFailed<ReadOutcome>>)>,
        Without<Received>,
    ),
>;
pub(super) type Pending<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Owner, &'static Read, &'static ChildOf),
    (
        Without<Submitted>,
        Without<BlockingTaskRunning<ReadOutcome>>,
    ),
>;
pub(super) type Active<'w, 's> =
    Query<'w, 's, (Entity, &'static Request, &'static ChildOf), Without<Drained>>;

type ReadyRequests<'w, 's> =
    Query<'w, 's, (), (With<Request>, With<Ready>, With<Drained>, Without<Failed>)>;

#[derive(SystemParam)]
pub(crate) struct Facts<'w, 's> {
    ready: ReadyRequests<'w, 's>,
    errors: Query<'w, 's, &'static Failed>,
    drained: Query<'w, 's, (), With<Drained>>,
    commands: Query<'w, 's, (&'static Owner, &'static Name), With<Pid>>,
    paths: Query<'w, 's, (&'static Owner, &'static Cwd), With<Opened>>,
}

impl Facts<'_, '_> {
    pub(crate) fn ready(&self, entity: Entity) -> bool {
        self.ready.contains(entity)
    }

    pub(crate) fn error(&self, entity: Entity) -> Option<&Failure> {
        self.errors.get(entity).ok().map(|error| &error.0)
    }

    pub(crate) fn drained(&self, entity: Entity) -> bool {
        self.drained.contains(entity)
    }

    pub(crate) fn uses(&self, entity: Entity, path: &Path) -> bool {
        let text = path.to_string_lossy();
        for (owner, command) in &self.commands {
            if owner.0 == entity && command.as_str().contains(text.as_ref()) {
                return true;
            }
        }
        for (owner, opened) in &self.paths {
            if owner.0 == entity && opened.0.starts_with(path) {
                return true;
            }
        }
        false
    }
}

pub(super) type DrainRequests<'w, 's> = Query<
    'w,
    's,
    Entity,
    (
        With<Request>,
        Without<Drained>,
        Or<(With<Failed>, With<Ready>)>,
    ),
>;

pub(super) type WakeRequests<'w, 's> =
    Query<'w, 's, Entity, (With<Request>, Without<Failed>, Without<Ready>)>;
