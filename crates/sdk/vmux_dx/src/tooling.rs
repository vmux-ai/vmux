use std::ffi::OsString;

use bevy_app::{App, PreUpdate, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::JobWake;
use vmux_ecs::cli::CliResult;
use vmux_ecs::{Operation, OperationState};
use vmux_job::JobSet;

use crate::debug::jobs::{Flight, PendingFlight};
use crate::execution::Failure;
use crate::platform::{DxPlatform, Host};
use crate::repository::Checkout;
use crate::storage::Storage;
use crate::storage_runtime::jobs::{Capture, Done, Inspect, PathMetadata, ToolOutput};
use crate::{Completion, Settings};
use jobs::{Acquire, CreateDirectory, Fingerprint, Handoff, Lock, SourceKey};

mod io;
pub(crate) mod jobs;
mod steps;

pub(crate) struct ToolingPlugin;

impl bevy_app::Plugin for ToolingPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            io::IoPlugin::<Inspect>::default(),
            io::IoPlugin::<SourceKey>::default(),
            io::IoPlugin::<CreateDirectory>::default(),
            io::IoPlugin::<Acquire>::default(),
            io::IoPlugin::<Capture>::default(),
            io::IoPlugin::<Handoff>::default(),
            steps::StepsPlugin,
        ))
        .configure_sets(
            Update,
            (Stage::Collect, Stage::Decide, Stage::Submit, Stage::Finish)
                .chain()
                .in_set(JobSet::Apply)
                .after(crate::Stage::Execute),
        )
        .configure_sets(
            Update,
            (DecideStep::Guard, DecideStep::Advance)
                .chain()
                .in_set(Stage::Decide),
        )
        .add_observer(accept)
        .add_systems(PreUpdate, cancel)
        .add_systems(Update, (cancel, guard).chain().in_set(DecideStep::Guard))
        .add_systems(Update, finish.in_set(Stage::Finish));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum DecideStep {
    Guard,
    Advance,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Stage {
    Collect,
    Decide,
    Submit,
    Finish,
}

#[derive(Component)]
pub(crate) struct Compiling(pub std::time::Instant);

#[derive(Component)]
pub(crate) struct Waiting;

#[derive(Component)]
pub(crate) struct Checked;

#[derive(EntityEvent)]
pub(crate) struct Requested {
    pub entity: Entity,
    pub checkout: Checkout,
    pub environment: crate::environment::Environment,
}

#[derive(Component)]
#[require(Phase)]
pub(super) struct Bootstrap;

#[derive(Component)]
pub(super) struct Caller(pub(super) Entity);

#[derive(Component)]
pub(super) struct Arguments(pub(super) Vec<OsString>);

#[derive(Component, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Phase {
    #[default]
    Manifest,
    Source,
    Cache,
    Create,
    Guard,
    Acquire,
    Recheck,
    Compile,
    Binary,
    Release,
    Handoff,
}

#[derive(Component)]
pub(super) struct Owner(pub(super) Entity);

#[derive(Component)]
pub(super) struct Io;

#[derive(Component)]
pub(super) struct Submitted;

#[derive(Component)]
pub(super) struct Received;

#[derive(Component)]
pub(super) struct Failed(pub(super) Failure);

#[derive(Component)]
pub(super) struct Complete;

#[derive(Component)]
pub(super) struct Guard;

pub(super) type Pending<'w, 's> = Query<'w, 's, &'static Owner, (With<Io>, Without<Received>)>;

pub(super) type Guards<'w, 's> = Query<'w, 's, &'static Owner, With<Guard>>;

pub(super) type Loans<'w, 's> = Query<'w, 's, &'static Lock, With<Bootstrap>>;

pub(super) type Flights<'w, 's> = Query<'w, 's, (&'static Owner, &'static Flight)>;

#[derive(SystemParam)]
pub(super) struct Scope<'w, 's> {
    pub(super) pending: Pending<'w, 's>,
    pub(super) guards: Guards<'w, 's>,
    pub(super) loans: Loans<'w, 's>,
    pub(super) flights: Flights<'w, 's>,
}

pub(super) type AdvanceRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Checkout,
        &'static Settings,
        &'static Arguments,
        &'static mut Phase,
    ),
    (With<Bootstrap>, Without<Failed>, Without<Complete>),
>;

pub(super) type AdvanceResults<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Owner,
        Option<&'static PathMetadata>,
        Option<&'static Fingerprint>,
        Option<&'static Done>,
        Option<&'static Lock>,
        Option<&'static ToolOutput>,
    ),
    With<Received>,
>;

type FinishRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Caller,
        Option<&'static Failed>,
        Option<&'static Complete>,
    ),
    With<Bootstrap>,
>;

fn accept(event: On<Requested>, existing: Query<(), With<Waiting>>, mut commands: Commands) {
    if existing.contains(event.entity) {
        return;
    }
    let policy = match crate::policy::Policy::configured(&event.environment) {
        Ok(policy) => policy,
        Err(error) => {
            commands
                .entity(event.entity)
                .insert(CliResult(Err(error.to_string())));
            return;
        }
    };
    let config = crate::project_config::DxProjectConfig::load(&event.checkout.root).ok();
    let Some(dx_dir) = config
        .as_ref()
        .and_then(|cfg| cfg.workspace.dx_dir.clone())
        .filter(|dir| !dir.is_empty())
    else {
        commands.entity(event.entity).insert(Checked);
        return;
    };
    let mut checkout = event.checkout.clone();
    checkout.target = crate::repository::CheckoutToolsRoot::from((&checkout, &event.environment))
        .0
        .join(".vmux/cargo");
    checkout.build_target = None;
    let root = commands
        .spawn((
            Bootstrap,
            Caller(event.entity),
            Phase::Manifest,
            Arguments(std::env::args_os().skip(1).collect()),
            Operation::bundle("dx.bootstrap").unwrap().running(),
            Settings(event.environment.clone()),
            Storage::new(policy),
            checkout.clone(),
            ChildOf(event.entity),
        ))
        .id();
    commands.spawn((
        Io,
        Owner(root),
        Inspect(checkout.root.join(dx_dir).join("Cargo.toml")),
        Operation::bundle("dx.bootstrap.io").unwrap(),
        ChildOf(root),
    ));
    commands.entity(event.entity).insert(Waiting);
}

fn guard(
    mut completions: MessageReader<Completion>,
    guards: Query<&Owner, With<Guard>>,
    mut requests: Query<&mut Phase, With<Bootstrap>>,
    mut commands: Commands,
) {
    for completion in completions.read() {
        let Ok(owner) = guards.get(completion.entity) else {
            continue;
        };
        if completion.attempt != 1 || completion.context != owner.0 {
            continue;
        }
        let Ok(mut phase) = requests.get_mut(owner.0) else {
            continue;
        };
        match &completion.result {
            Ok(_) => {
                *phase = if *phase == Phase::Guard {
                    Phase::Acquire
                } else {
                    Phase::Compile
                }
            }
            Err(error) => {
                commands.entity(owner.0).insert(Failed(error.clone()));
            }
        }
        commands.entity(completion.entity).despawn();
    }
}

fn cancel(
    requests: Query<(Entity, &Caller, Option<&ChildOf>), With<Bootstrap>>,
    invocations: Query<(), With<Waiting>>,
    children: Query<(Entity, &Owner)>,
    mut commands: Commands,
) {
    for (entity, caller, parent) in &requests {
        if Host::signal_pending().is_none()
            && parent.is_some_and(|parent| parent.parent() == caller.0)
            && invocations.contains(caller.0)
        {
            continue;
        };
        let signal = Host::signal_pending().unwrap_or(15);
        commands.entity(entity).insert((
            Failed(Failure::interrupted(signal)),
            OperationState::Canceled,
        ));
        for (child, owner) in &children {
            if owner.0 == entity {
                commands.entity(child).insert(OperationState::Canceled);
            }
        }
    }
}

fn finish(
    requests: FinishRequests,
    flights: Query<(&Owner, &Flight)>,
    children: Query<(Entity, &Owner)>,
    guards: Query<(), With<Guard>>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (entity, caller, failed, complete) in &requests {
        if failed.is_none() && complete.is_none() {
            continue;
        }
        if flights
            .iter()
            .any(|(owner, flight)| owner.0 == entity && (flight).pending())
        {
            continue;
        }
        if children
            .iter()
            .any(|(child, owner)| owner.0 == entity && guards.contains(child))
        {
            continue;
        }
        let mut child_exists = false;
        for (child, owner) in &children {
            if owner.0 == entity {
                commands.entity(child).despawn();
                child_exists = true;
            }
        }
        if child_exists {
            wake.0.wake_by_ref();
            continue;
        }
        if commands.get_entity(caller.0).is_err() {
            commands.entity(entity).despawn();
            wake.0.wake_by_ref();
            continue;
        };
        match failed {
            Some(failed) => {
                commands.entity(caller.0).insert((
                    crate::tui::FailedDiagnostic(failed.0.to_string()),
                    CliResult(Ok(failed.0.code() as u8)),
                ));
            }
            None => {
                commands.entity(caller.0).insert(Checked);
            }
        }
        commands.entity(caller.0).remove::<Waiting>();
        commands.entity(entity).despawn();
        wake.0.wake_by_ref();
    }
}
