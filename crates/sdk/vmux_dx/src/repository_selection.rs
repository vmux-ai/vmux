use std::collections::BTreeSet;
use std::env;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;

use bevy_app::{App, PreStartup, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::{CliArgOsValue, CliInvocation, CliOutcome, CliWake};
use vmux_ecs::{Cwd, JobWake, OperationBundle, OperationState, Order};
use vmux_job::{JobSet, WorkerTaskPlugin};

use crate::debug::jobs::{Flight, FlightPending};
use crate::doctor::{DoctorProbeSnapshot, StandaloneDoctor};
use crate::environment::{EnvVar, ProcessEnvironment};
use crate::platform::SignalPending;
use crate::project_config::{HasProjectManifest, IsWorkspaceManifest};
use crate::project_kind::IsExternalProjectRoot;
use crate::repository::{Checkout, ConfiguredTarget, Read};
use crate::{Accepted, Completed};

pub use state::Input;
use state::{
    Choice, Common, CommonRead, Directory, Inspected, Listed, Location, Missing, Normalized,
    Origin, Received, RootRead, RootSetting, Scan, Scanned, Seeded, Worktree, WorktreesRead,
};

mod scan;
mod state;

pub(crate) struct RepositorySelectionPlugin;

impl bevy_app::Plugin for RepositorySelectionPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ProcessEnvironment>()
            .add_plugins((
                WorkerTaskPlugin::<scan::ReadOutcome>::default(),
                scan::ScanPlugin,
            ))
            .add_systems(PreStartup, ensure_job_wake)
            .configure_sets(Update, Stage::Resolve.in_set(JobSet::Apply))
            .configure_sets(
                Update,
                (Step::Prepare, Step::Scan, Step::Select)
                    .chain()
                    .in_set(Stage::Resolve),
            )
            .configure_sets(
                Update,
                (PrepareStep::Locate, PrepareStep::Inspect)
                    .chain()
                    .in_set(Step::Prepare),
            )
            .add_systems(
                Update,
                (request, seed, locate).chain().in_set(PrepareStep::Locate),
            )
            .add_systems(
                Update,
                (inspect, cancel).chain().in_set(PrepareStep::Inspect),
            )
            .add_systems(
                Update,
                (settle, choose, finish).chain().in_set(Step::Select),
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

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum PrepareStep {
    Locate,
    Inspect,
}

fn ensure_job_wake(
    wake: Option<Res<JobWake>>,
    cli_wake: Option<Res<CliWake>>,
    mut commands: Commands,
) {
    if wake.is_none() {
        let target = cli_wake.map_or_else(CliWake::current, |wake| wake.clone());
        commands.insert_resource(JobWake(Arc::new(target).into()));
    }
}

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
        let path = match CliArgOsValue::from((invocation, "root")).0 {
            Some(path) => PathBuf::from(path),
            None => match env::current_dir() {
                Ok(path) => path,
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(CliOutcome(Err(error.to_string())));
                    continue;
                }
            },
        };
        let branch = CliArgOsValue::from((invocation, "branch"))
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
                    client: IsWorkspaceManifest::from(path.as_path()).0,
                    cloud: path.join("Cargo.toml").is_file()
                        && (path.join("dx/vmux.ron").is_file()
                            || path.join("dx/feature.ron").is_file()
                            || path.join("docker-compose.yml").is_file()
                            || path.join(".gitmodules").is_file()),
                    external: input.allow_external && IsExternalProjectRoot::from(path.as_path()).0,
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
            Without<Accepted>,
            Without<CliOutcome>,
        ),
    >,
    mut scans: Query<(Entity, &Scan, &mut OperationState), Without<Read>>,
    mut reads: Query<(&ChildOf, &mut OperationState), (With<Read>, Without<Scan>)>,
    flights: Query<&Flight>,
    mut commands: Commands,
) {
    let pending = SignalPending::from(());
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

fn settle(
    requests: Query<(Entity, &Children), (With<Scanned>, Without<Inspected>, Without<CliOutcome>)>,
    completed: Query<Entity, (With<Scan>, With<Completed>)>,
    scans: Query<Entity, With<Scan>>,
    worktrees: Query<(Entity, &Cwd, &Worktree, &ChildOf)>,
    mut commands: Commands,
) {
    for (request, children) in &requests {
        if children
            .iter()
            .any(|child| scans.contains(child) && !completed.contains(child))
        {
            continue;
        }
        let mut paths = BTreeSet::new();
        for (entity, cwd, worktree, parent) in &worktrees {
            if parent.parent() == request && !worktree.cloud && !paths.insert(cwd.0.clone()) {
                commands.entity(entity).despawn();
            }
        }
        commands.entity(request).insert(Inspected);
    }
}

fn choose(
    requests: Query<
        (Entity, &Input, &Location),
        (With<Inspected>, Without<Choice>, Without<CliOutcome>),
    >,
    worktrees: Query<(Entity, &Cwd, &Worktree, &ChildOf)>,
    mut commands: Commands,
) {
    if SignalPending::from(()).0.is_some() {
        return;
    }
    for (request, input, location) in &requests {
        let Some(name) = &input.branch else {
            commands.entity(request).insert(Choice(location.0));
            continue;
        };
        let mut best = None;
        let mut ambiguous = false;
        for (entity, folder, worktree, parent) in &worktrees {
            if parent.parent() != request {
                continue;
            }
            let rank = if worktree.branch.as_deref() == Some(name.as_os_str()) {
                if worktree.cloud { 0 } else { 1 }
            } else if folder.0.file_name() == Some(name.as_os_str()) {
                if worktree.cloud { 2 } else { 3 }
            } else {
                continue;
            };
            match best {
                None => {
                    best = Some((entity, rank));
                    ambiguous = false;
                }
                Some((_, previous)) if rank < previous => {
                    best = Some((entity, rank));
                    ambiguous = false;
                }
                Some((_, previous)) if rank == previous => ambiguous = true,
                _ => {}
            }
        }
        if ambiguous {
            let error = if best.is_some_and(|(_, rank)| rank >= 2) {
                "Worktree alias is ambiguous; use the full branch name"
            } else {
                "Branch matches multiple worktrees"
            };
            commands
                .entity(request)
                .insert(CliOutcome(Err(error.into())));
        } else if let Some((entity, _)) = best {
            commands.entity(request).insert(Choice(entity));
        } else {
            commands.entity(request).insert(CliOutcome(Err(
                "Branch has no worktree; create its worktree explicitly first".into(),
            )));
        }
    }
}

fn finish(
    requests: Query<(Entity, &Input, &Choice), (Without<Checkout>, Without<CliOutcome>)>,
    folders: Query<&Cwd>,
    process_env: Res<ProcessEnvironment>,
    mut commands: Commands,
) {
    if SignalPending::from(()).0.is_some() {
        return;
    }
    for (entity, input, choice) in &requests {
        let Ok(folder) = folders.get(choice.0) else {
            continue;
        };
        let mut root = folder.0.clone();
        let is_cloud = root.join("dx/vmux.ron").is_file()
            || root.join("dx/feature.ron").is_file()
            || root.join("docker-compose.yml").is_file()
            || root.join(".gitmodules").is_file();
        let is_external =
            input.allow_external && !is_cloud && IsExternalProjectRoot::from(root.as_path()).0;
        if !is_external && !HasProjectManifest::from(root.as_path()).0 {
            let nested = root.join("client");
            if HasProjectManifest::from(nested.as_path()).0 {
                root = nested;
            } else if let Some(sibling) = root.parent().map(|parent| parent.join("vmux"))
                && HasProjectManifest::from(sibling.as_path()).0
            {
                root = sibling;
            }
        }
        if !is_external && !HasProjectManifest::from(root.as_path()).0 {
            commands.entity(entity).insert(CliOutcome(Err(
                "Selected checkout has no initialized Vmux project manifest (vmux.toml)".into(),
            )));
            continue;
        }
        let root = match root.canonicalize() {
            Ok(root) => root,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(CliOutcome(Err(error.to_string())));
                continue;
            }
        };
        match ConfiguredTarget::try_from((
            root.as_path(),
            EnvVar::from((&process_env.0, "CARGO_TARGET_DIR")).0,
            EnvVar::from((&process_env.0, "CARGO_BUILD_TARGET")).0,
        )) {
            Ok(configured) => {
                commands.entity(entity).insert(Checkout {
                    root,
                    target: configured.target,
                    build_target: configured.build_target,
                });
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(CliOutcome(Err(error.to_string())));
            }
        }
    }
}
