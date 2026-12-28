use std::ffi::OsString;
use std::path::PathBuf;

use bevy_app::{App, PreStartup, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::JobWake;
use vmux_ecs::cli::{CliInvocation, CliOutcome, CliWake};
use vmux_ecs::{Cwd, OperationBundle, OperationState, Order};
use vmux_job::{BlockingTaskPlugin, JobSet};

use crate::Completed;
use crate::debug::jobs::{Flight, FlightPending};
use crate::doctor::{DoctorProbeSnapshot, StandaloneDoctor};
use crate::project_config::ProjectConfigLoader;
use crate::project_kind::ProjectKind;
use crate::repository::Checkout;
use crate::repository::Read;

mod resolution;
mod scan;

pub(crate) struct RepositorySelectionPlugin;

impl bevy_app::Plugin for RepositorySelectionPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            BlockingTaskPlugin::<scan::ReadOutcome>::default(),
            scan::ScanPlugin,
            resolution::ResolutionPlugin,
        ))
        .add_systems(PreStartup, ensure_job_wake)
        .configure_sets(Update, Stage::Resolve.in_set(JobSet::Apply))
        .configure_sets(
            Update,
            (Step::Prepare, Step::Scan, Step::Select)
                .chain()
                .in_set(Stage::Resolve),
        )
        .add_systems(
            Update,
            (request, seed, locate, inspect, cancel)
                .chain()
                .in_set(Step::Prepare),
        );
    }
}

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum Stage {
    Resolve,
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Step {
    Prepare,
    Scan,
    Select,
}

fn ensure_job_wake(
    wake: Option<Res<JobWake>>,
    cli_wake: Option<Res<CliWake>>,
    mut commands: Commands,
) {
    if wake.is_none() {
        let target = cli_wake.map_or_else(CliWake::current, |wake| wake.clone());
        commands.insert_resource(JobWake(std::sync::Arc::new(target).into()));
    }
}

#[derive(Component)]
pub struct Input {
    pub path: PathBuf,
    pub branch: Option<OsString>,
    pub allow_external: bool,
}

#[derive(Component)]
struct Seeded;

#[derive(Component)]
struct Directory {
    client: bool,
    cloud: bool,
    external: bool,
}

#[derive(Component)]
pub(super) struct Location(pub(super) Entity);

#[derive(Component)]
pub(super) struct Inspected;

#[derive(Component)]
pub(super) struct Worktree {
    pub(super) branch: Option<OsString>,
    pub(super) cloud: bool,
}

#[derive(Component)]
pub(super) struct Choice(pub(super) Entity);

fn request(
    requests: Query<
        (Entity, &CliInvocation),
        (
            Without<Input>,
            Without<Checkout>,
            Without<DoctorProbeSnapshot>,
            Without<StandaloneDoctor>,
            Without<CliOutcome>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, invocation) in &requests {
        if invocation.command.starts_with("dx.ci.")
            || invocation.command.starts_with("dx.workflow.")
            || invocation.command == "dx.check"
            || invocation.command.starts_with("dx.check.")
            || invocation.command.starts_with("dx.demo.")
            || invocation.command.starts_with("dx.wt.")
            || invocation.command.starts_with("dx.worktree.")
            || invocation.command.starts_with("dx.new.")
        {
            continue;
        }
        if !invocation.command.starts_with("dx.")
            || ["dx.help", "dx.update", "dx.tui", "dx.new", "dx.init"]
                .contains(&invocation.command.as_str())
        {
            continue;
        }
        let path = match vmux_ecs::cli::CliArgOsValue::from((invocation, "root")).0 {
            Some(path) => PathBuf::from(path),
            None => match std::env::current_dir() {
                Ok(path) => path,
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(CliOutcome(Err(error.to_string())));
                    continue;
                }
            },
        };
        let branch = vmux_ecs::cli::CliArgOsValue::from((invocation, "branch"))
            .0
            .map(OsString::from);
        let allow_external = branch.is_none()
            && !matches!(invocation.command.as_str(), "dx.ci-scope" | "dx.ci-native");
        commands.entity(entity).insert(Input {
            path,
            branch,
            allow_external,
        });
    }
}

fn seed(
    requests: Query<(Entity, &Input), (Without<Seeded>, Without<CliOutcome>)>,
    mut commands: Commands,
) {
    for (entity, input) in &requests {
        let mut path = match input.path.canonicalize() {
            Ok(path) => path,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(CliOutcome(Err(error.to_string())));
                continue;
            }
        };
        let mut order = 0;
        loop {
            commands.spawn((
                Cwd(path.clone()),
                Directory {
                    client: ProjectConfigLoader::is_workspace_manifest(&path),
                    cloud: path.join("Cargo.toml").is_file()
                        && (path.join("dx/vmux.ron").is_file()
                            || path.join("dx/feature.ron").is_file()
                            || path.join("docker-compose.yml").is_file()
                            || path.join(".gitmodules").is_file()),
                    external: input.allow_external && ProjectKind::is_external_root(&path),
                },
                Order(order),
                ChildOf(entity),
                Completed,
            ));
            if !path.pop() {
                break;
            }
            order += 1;
        }
        commands.entity(entity).insert(Seeded);
    }
}

fn locate(
    requests: Query<
        (Entity, &Input, Option<&CliInvocation>),
        (
            With<Seeded>,
            Without<Location>,
            Without<StandaloneDoctor>,
            Without<CliOutcome>,
        ),
    >,
    directories: Query<(Entity, &Directory, &Order, &ChildOf)>,
    mut commands: Commands,
) {
    for (request, input, invocation) in &requests {
        let mut nearest = None;
        for (entity, directory, order, parent) in &directories {
            let eligible =
                directory.client || directory.cloud || (input.allow_external && directory.external);
            if parent.parent() != request || !eligible {
                continue;
            }
            if nearest.is_none_or(|(_, previous)| order.0 < previous) {
                nearest = Some((entity, order.0));
            }
        }
        match nearest {
            Some((entity, _)) => {
                commands.entity(request).insert(Location(entity));
            }
            None => {
                if invocation.is_some_and(|item| item.command == "dx.doctor") {
                    commands.entity(request).insert(StandaloneDoctor);
                    continue;
                }
                let message = if input.allow_external {
                    "Not inside a Vmux project or repository; use --root PATH"
                } else {
                    "Not inside a Vmux repository; use --root PATH"
                };
                commands
                    .entity(request)
                    .insert(CliOutcome(Err(message.into())));
            }
        }
    }
}

#[derive(Component)]
pub(super) struct Scanned;

#[derive(Component)]
pub(super) struct Scan {
    pub(super) cloud: bool,
    pub(super) nested: bool,
    pub(super) owner: Entity,
}

#[derive(Component)]
pub(super) struct Listed;

#[derive(Component)]
pub(super) struct Common(pub(super) PathBuf);

#[derive(Component)]
pub(super) struct RootSetting(pub(super) Option<PathBuf>);

#[derive(Component)]
pub(super) struct Normalized;

#[derive(Component)]
pub(super) struct Origin(pub(super) Entity);

#[derive(Component)]
pub(super) struct WorktreesRead;

#[derive(Component)]
pub(super) struct CommonRead;

#[derive(Component)]
pub(super) struct RootRead;

#[derive(Component)]
pub(super) struct Received(pub(super) String);

#[derive(Component)]
pub(super) struct Missing;

fn inspect(
    requests: Query<(Entity, &Input, &Location), (Without<Scanned>, Without<CliOutcome>)>,
    directories: Query<(&Cwd, &Directory)>,
    mut commands: Commands,
) {
    for (entity, input, location) in &requests {
        if input.branch.is_none() {
            commands.entity(entity).insert((Scanned, Inspected));
            continue;
        }
        let Ok((cwd, directory)) = directories.get(location.0) else {
            continue;
        };
        commands.spawn((
            OperationBundle::named("dx.repository.scan").running(),
            Cwd(cwd.0.clone()),
            Scan {
                cloud: directory.cloud,
                nested: false,
                owner: entity,
            },
            ChildOf(entity),
        ));
        commands.entity(entity).insert(Scanned);
    }
}

fn cancel(
    requests: Query<
        Entity,
        (
            With<Input>,
            Without<Checkout>,
            Without<crate::Accepted>,
            Without<CliOutcome>,
        ),
    >,
    mut scans: Query<(Entity, &Scan, &mut OperationState), Without<Read>>,
    mut reads: Query<(&ChildOf, &mut OperationState), (With<Read>, Without<Scan>)>,
    flights: Query<&Flight>,
    mut commands: Commands,
) {
    let pending = crate::platform::SignalPending::from(());
    let Some(signal) = pending.0 else {
        return;
    };
    for entity in &requests {
        if !pending.1 && !flights.iter().any(|flight| FlightPending::from(flight).0) {
            commands
                .entity(entity)
                .insert(CliOutcome(Ok((128 + signal) as u8)));
        }
        for (scan_entity, scan, mut state) in &mut scans {
            if scan.owner != entity {
                continue;
            }
            *state = OperationState::Canceled;
            for (parent, mut state) in &mut reads {
                if parent.parent() == scan_entity {
                    *state = OperationState::Canceled;
                }
            }
        }
    }
}
