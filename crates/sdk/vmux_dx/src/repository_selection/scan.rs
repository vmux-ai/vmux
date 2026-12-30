use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Output;
use std::str;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::JobWake;
use vmux_ecs::cli::CliOutcome;
use vmux_ecs::{Cwd, OperationBundle, OperationState};
use vmux_job::{
    CancelToken, JobSet, Lane, WorkerRuntime, WorkerTaskFailed, WorkerTaskRunning,
    WorkerTaskSpawned,
};

use super::{
    Common, CommonRead, Input, Listed, Missing, Normalized, Origin, Received, RootRead,
    RootSetting, Scan, Step, Worktree, WorktreesRead,
};
use crate::Completed;
use crate::debug::jobs::{Flight, Guard};
use crate::project_config::HasProjectManifest;
use crate::repository::{Read, ReadOutput};

pub(super) struct ScanPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ScanPhase {
    Collect,
    Discover,
}

impl bevy_app::Plugin for ScanPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (ScanPhase::Collect, ScanPhase::Discover)
                .chain()
                .in_set(Step::Scan),
        )
        .add_systems(Update, submit.in_set(JobSet::Submit))
        .add_systems(
            Update,
            (collect, collect_worktrees, collect_common, collect_root)
                .chain()
                .in_set(ScanPhase::Collect),
        )
        .add_systems(
            Update,
            (schedule, normalize, discover)
                .chain()
                .in_set(ScanPhase::Discover),
        );
    }
}

#[derive(Component)]
pub(super) struct ReadOutcome {
    result: Result<Output, String>,
    _guard: Arc<Guard>,
}

#[derive(Component)]
struct Submitted;

#[derive(Component)]
struct SubmittedParent(Entity);

fn submit(
    pending: Query<
        (Entity, &Read, &ChildOf, &OperationState),
        (Without<Submitted>, Without<WorkerTaskRunning<ReadOutcome>>),
    >,
    wake: Res<JobWake>,
    runtime: Res<WorkerRuntime>,
    mut commands: Commands,
) {
    for (entity, read, parent, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let read = read.clone();
        let complete = Arc::new(AtomicBool::new(false));
        let flight = Flight(complete.clone());
        let guard = Arc::new(Guard::from((
            None,
            Vec::new(),
            complete,
            wake.0.clone(),
            None,
        )));
        if WorkerTaskSpawned::from((
            &*runtime,
            Some(&*wake),
            &mut commands,
            entity,
            Lane::Process,
            move |cancel: CancelToken| ReadOutcome {
                result: ReadOutput::try_from((read, cancel)).map(|output| output.0),
                _guard: guard,
            },
        ))
        .0
        {
            commands.entity(entity).insert((
                Submitted,
                SubmittedParent(parent.parent()),
                flight,
                OperationState::Running,
            ));
        }
    }
}

fn schedule(
    scans: Query<
        (
            Entity,
            &Scan,
            &Cwd,
            &ChildOf,
            Option<&Listed>,
            Option<&Common>,
        ),
        (Without<RootSetting>, Without<Completed>),
    >,
    requests: Query<Entity, (With<Input>, Without<CliOutcome>)>,
    reads: Query<&OperationState, With<Read>>,
    running: Query<Entity, With<crate::Running>>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    if crate::platform::SignalPending::from(()).0.is_some()
        || !running.is_empty()
        || reads
            .iter()
            .any(|state| matches!(state, OperationState::Pending | OperationState::Running))
    {
        return;
    }
    for (entity, scan, cwd, parent, listed, common) in &scans {
        if parent.parent() != scan.owner || !requests.contains(scan.owner) {
            continue;
        }
        let arguments = if listed.is_none() {
            vec!["worktree", "list", "--porcelain", "-z"]
        } else if common.is_none() {
            vec!["rev-parse", "--path-format=absolute", "--git-common-dir"]
        } else {
            vec!["config", "--local", "--get", "core.worktree"]
        };
        let read = Read {
            root: cwd.0.clone(),
            arguments,
        };
        let mut child = commands.spawn((
            OperationBundle::named("dx.repository.read"),
            read,
            ChildOf(entity),
        ));
        if listed.is_none() {
            child.insert(WorktreesRead);
        } else if common.is_none() {
            child.insert(CommonRead);
        } else {
            child.insert(RootRead);
        }
        wake.0.wake_by_ref();
        break;
    }
}

fn collect(
    receipts: Query<
        (
            Entity,
            Has<RootRead>,
            Option<&ReadOutcome>,
            Option<&WorkerTaskFailed<ReadOutcome>>,
            &SubmittedParent,
            &ChildOf,
        ),
        (
            Or<(With<ReadOutcome>, With<WorkerTaskFailed<ReadOutcome>>)>,
            Without<Completed>,
        ),
    >,
    scans: Query<(&Scan, &ChildOf)>,
    requests: Query<Entity, (With<Input>, Without<CliOutcome>)>,
    mut commands: Commands,
) {
    for (entity, root, outcome, failed, submitted_parent, parent) in &receipts {
        if crate::platform::SignalPending::from(()).0.is_some() {
            commands
                .entity(entity)
                .insert((Completed, OperationState::Canceled))
                .try_remove::<(ReadOutcome, WorkerTaskFailed<ReadOutcome>)>();
            continue;
        }
        let Ok((scan, request)) = scans.get(parent.parent()) else {
            continue;
        };
        if submitted_parent.0 != parent.parent()
            || request.parent() != scan.owner
            || !requests.contains(scan.owner)
        {
            commands
                .entity(entity)
                .insert((Completed, OperationState::Canceled))
                .try_remove::<(ReadOutcome, WorkerTaskFailed<ReadOutcome>)>();
            continue;
        }
        let result = match (outcome, failed) {
            (Some(outcome), _) => &outcome.result,
            (None, Some(failed)) => {
                commands
                    .entity(scan.owner)
                    .insert(CliOutcome(Err(failed.error.to_string())));
                commands
                    .entity(entity)
                    .insert((Completed, OperationState::Failed))
                    .try_remove::<(ReadOutcome, WorkerTaskFailed<ReadOutcome>)>();
                continue;
            }
            (None, None) => continue,
        };
        let output = match result {
            Ok(output) => output,
            Err(error) => {
                commands
                    .entity(scan.owner)
                    .insert(CliOutcome(Err(error.clone())));
                commands
                    .entity(entity)
                    .insert((Completed, OperationState::Failed))
                    .try_remove::<(ReadOutcome, WorkerTaskFailed<ReadOutcome>)>();
                continue;
            }
        };
        let missing = root && output.status.code() == Some(1);
        if !(output.status.success() || missing) {
            commands.entity(scan.owner).insert(CliOutcome(Err(format!(
                "Git repository read failed: {}: {}",
                output.status,
                String::from_utf8_lossy(&output.stderr)
            ))));
            commands
                .entity(entity)
                .insert((Completed, OperationState::Failed))
                .try_remove::<(ReadOutcome, WorkerTaskFailed<ReadOutcome>)>();
            continue;
        }
        let text = match str::from_utf8(&output.stdout) {
            Ok(text) => text,
            Err(error) => {
                commands
                    .entity(scan.owner)
                    .insert(CliOutcome(Err(error.to_string())));
                commands
                    .entity(entity)
                    .insert((Completed, OperationState::Failed))
                    .try_remove::<(ReadOutcome, WorkerTaskFailed<ReadOutcome>)>();
                continue;
            }
        };
        let mut receipt = commands.entity(entity);
        receipt
            .insert(Received(text.to_owned()))
            .try_remove::<(ReadOutcome, WorkerTaskFailed<ReadOutcome>)>();
        if missing {
            receipt.insert(Missing);
        }
    }
}

fn collect_worktrees(
    receipts: Query<(Entity, &Received, &ChildOf), (With<WorktreesRead>, Without<Completed>)>,
    scans: Query<&Scan>,
    mut commands: Commands,
) {
    for (entity, received, parent) in &receipts {
        let Ok(scan) = scans.get(parent.parent()) else {
            continue;
        };
        let mut path = None;
        let mut branch = None;
        for value in received.0.split('\0') {
            if let Some(value) = value.strip_prefix("worktree ") {
                path = Some(PathBuf::from(value));
            } else if let Some(value) = value.strip_prefix("branch refs/heads/") {
                branch = Some(OsString::from(value));
            } else if value.is_empty()
                && let Some(path) = path.take()
            {
                commands.spawn((
                    Cwd(path),
                    Worktree {
                        branch: branch.take(),
                        cloud: scan.cloud,
                    },
                    Origin(parent.parent()),
                    ChildOf(scan.owner),
                    Completed,
                ));
            }
        }
        commands.entity(parent.parent()).insert(Listed);
        commands
            .entity(entity)
            .insert((Completed, OperationState::Succeeded))
            .remove::<Received>();
    }
}

fn collect_common(
    receipts: Query<(Entity, &Received, &ChildOf), (With<CommonRead>, Without<Completed>)>,
    mut commands: Commands,
) {
    for (entity, received, parent) in &receipts {
        commands
            .entity(parent.parent())
            .insert(Common(PathBuf::from(received.0.trim())));
        commands
            .entity(entity)
            .insert((Completed, OperationState::Succeeded))
            .remove::<Received>();
    }
}

fn collect_root(
    receipts: Query<
        (Entity, &Received, &ChildOf, Has<Missing>),
        (With<RootRead>, Without<Completed>),
    >,
    mut commands: Commands,
) {
    for (entity, received, parent, missing) in &receipts {
        let root = if missing {
            None
        } else {
            Some(PathBuf::from(received.0.trim()))
        };
        commands.entity(parent.parent()).insert(RootSetting(root));
        commands
            .entity(entity)
            .insert((Completed, OperationState::Succeeded))
            .remove::<Received>();
    }
}

fn normalize(
    scans: Query<(Entity, &Scan, &Common, &RootSetting), Without<Normalized>>,
    mut worktrees: Query<(Entity, &mut Cwd, &Origin), With<Worktree>>,
    mut commands: Commands,
) {
    for (entity, scan, common, setting) in &scans {
        let primary = match &setting.0 {
            Some(path) => match common.0.join(path).canonicalize() {
                Ok(path) => Some(path),
                Err(error) => {
                    commands
                        .entity(scan.owner)
                        .insert(CliOutcome(Err(error.to_string())));
                    continue;
                }
            },
            None => None,
        };
        for (candidate, mut cwd, origin) in &mut worktrees {
            if origin.0 != entity {
                continue;
            }
            if let Some(primary) = &primary
                && cwd.0 == common.0
            {
                cwd.0 = primary.clone();
            }
            if scan.nested {
                if !cwd.0.join(".git").exists() {
                    commands.entity(candidate).despawn();
                    continue;
                }
                match cwd.0.canonicalize() {
                    Ok(path) => cwd.0 = path,
                    Err(error) => {
                        commands
                            .entity(scan.owner)
                            .insert(CliOutcome(Err(error.to_string())));
                        break;
                    }
                }
            }
        }
        commands.entity(entity).insert(Normalized);
    }
}

fn discover(
    scans: Query<(Entity, &Scan, &ChildOf), (With<Normalized>, Without<Completed>)>,
    known: Query<(&Cwd, &Scan)>,
    worktrees: Query<(&Cwd, &Origin), With<Worktree>>,
    requests: Query<Entity, (With<Input>, Without<CliOutcome>)>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (entity, scan, parent) in &scans {
        if parent.parent() != scan.owner || !requests.contains(scan.owner) {
            commands
                .entity(entity)
                .insert((Completed, OperationState::Canceled));
            continue;
        }
        let mut paths = BTreeSet::new();
        for (cwd, previous) in &known {
            if previous.owner == scan.owner {
                paths.insert(cwd.0.clone());
            }
        }
        if scan.cloud {
            for (cwd, origin) in &worktrees {
                if origin.0 != entity {
                    continue;
                }
                let mut candidates = vec![cwd.0.join("client")];
                if let Some(parent) = cwd.0.parent() {
                    candidates.push(parent.join("vmux"));
                }
                for client in candidates {
                    if !HasProjectManifest::from(client.as_path()).0
                        || !client.join(".git").exists()
                        || !paths.insert(client.clone())
                    {
                        continue;
                    }
                    commands.spawn((
                        OperationBundle::named("dx.repository.scan").running(),
                        Cwd(client),
                        Scan {
                            cloud: false,
                            nested: true,
                            owner: scan.owner,
                        },
                        ChildOf(scan.owner),
                    ));
                    wake.0.wake_by_ref();
                }
            }
        }
        commands
            .entity(entity)
            .insert((Completed, OperationState::Succeeded));
    }
}
