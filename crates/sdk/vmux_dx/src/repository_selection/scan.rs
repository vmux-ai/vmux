use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::PathBuf;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::JobWake;
use vmux_ecs::cli::CliResult;
use vmux_ecs::{Cwd, Operation, OperationState};
use vmux_job::{JobOwner, JobOwnerOps, JobRequest, JobResult};

use super::{
    Common, CommonRead, Input, Listed, Missing, Normalized, Origin, Received, RootRead,
    RootSetting, Scan, Step, Worktree, WorktreesRead,
};
use crate::Completed;
use crate::driver::debug::Task;
use crate::driver::repository::Read;
use crate::project_config::ProjectConfigLoader;
use crate::signals::SignalDriver;

pub(super) struct ScanPlugin;

impl bevy_app::Plugin for ScanPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                collect,
                collect_worktrees,
                collect_common,
                collect_root,
                schedule,
                normalize,
                discover,
            )
                .chain()
                .in_set(Step::Scan),
        );
    }
}

type Scheduling<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Scan,
        &'static Cwd,
        &'static ChildOf,
        Option<&'static Listed>,
        Option<&'static Common>,
    ),
    (Without<RootSetting>, Without<Completed>),
>;

fn schedule(
    scans: Scheduling,
    requests: Query<Entity, (With<Input>, Without<CliResult>)>,
    reads: Query<&OperationState, With<Read>>,
    running: Query<Entity, With<crate::Running>>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    if SignalDriver::pending().is_some()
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
        let (task, flight) = Task::new(read.clone(), None, Vec::new(), wake.0.clone());
        let mut child = commands.spawn((
            Operation::bundle("dx.repository.read").unwrap(),
            JobRequest(task),
            flight,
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

type Receipts<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Has<RootRead>,
        &'static JobResult<Task<Read>>,
        &'static JobOwner<Task<Read>>,
        &'static ChildOf,
    ),
    Without<Completed>,
>;

fn collect(
    receipts: Receipts,
    scans: Query<(&Scan, &ChildOf)>,
    requests: Query<Entity, (With<Input>, Without<CliResult>)>,
    mut commands: Commands,
) {
    for (entity, root, result, owner, parent) in &receipts {
        if SignalDriver::pending().is_some() {
            commands
                .entity(entity)
                .insert((Completed, OperationState::Canceled));
            continue;
        }
        let Ok((scan, request)) = scans.get(parent.parent()) else {
            continue;
        };
        if !JobOwnerOps(owner).accepts(Some(parent))
            || request.parent() != scan.owner
            || !requests.contains(scan.owner)
        {
            commands
                .entity(entity)
                .insert((Completed, OperationState::Canceled));
            continue;
        }
        let report = match &result.0 {
            Ok(report) => report,
            Err(error) => {
                commands
                    .entity(scan.owner)
                    .insert(CliResult(Err(error.clone())));
                commands
                    .entity(entity)
                    .insert((Completed, OperationState::Failed));
                continue;
            }
        };
        let output = match &report.result {
            Ok(output) => output,
            Err(error) => {
                commands
                    .entity(scan.owner)
                    .insert(CliResult(Err(error.clone())));
                commands
                    .entity(entity)
                    .insert((Completed, OperationState::Failed));
                continue;
            }
        };
        let missing = root && output.status.code() == Some(1);
        if !(output.status.success() || missing) {
            commands.entity(scan.owner).insert(CliResult(Err(format!(
                "Git repository read failed: {}: {}",
                output.status,
                String::from_utf8_lossy(&output.stderr)
            ))));
            commands
                .entity(entity)
                .insert((Completed, OperationState::Failed));
            continue;
        }
        let text = match std::str::from_utf8(&output.stdout) {
            Ok(text) => text,
            Err(error) => {
                commands
                    .entity(scan.owner)
                    .insert(CliResult(Err(error.to_string())));
                commands
                    .entity(entity)
                    .insert((Completed, OperationState::Failed));
                continue;
            }
        };
        let mut receipt = commands.entity(entity);
        receipt
            .insert(Received(text.to_owned()))
            .remove::<JobResult<Task<Read>>>();
        if missing {
            receipt.insert(Missing);
        }
    }
}

type WorktreeReceipts<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Received, &'static ChildOf),
    (With<WorktreesRead>, Without<Completed>),
>;
type CommonReceipts<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Received, &'static ChildOf),
    (With<CommonRead>, Without<Completed>),
>;
type RootReceipts<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Received, &'static ChildOf, Has<Missing>),
    (With<RootRead>, Without<Completed>),
>;

fn collect_worktrees(receipts: WorktreeReceipts, scans: Query<&Scan>, mut commands: Commands) {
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

fn collect_common(receipts: CommonReceipts, mut commands: Commands) {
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

fn collect_root(receipts: RootReceipts, mut commands: Commands) {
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
                        .insert(CliResult(Err(error.to_string())));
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
                            .insert(CliResult(Err(error.to_string())));
                        break;
                    }
                }
            }
        }
        commands.entity(entity).insert(Normalized);
    }
}

type Discovering<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Scan, &'static ChildOf),
    (With<Normalized>, Without<Completed>),
>;

fn discover(
    scans: Discovering,
    known: Query<(&Cwd, &Scan)>,
    worktrees: Query<(&Cwd, &Origin), With<Worktree>>,
    requests: Query<Entity, (With<Input>, Without<CliResult>)>,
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
                    if !ProjectConfigLoader::has_manifest(&client)
                        || !client.join(".git").exists()
                        || !paths.insert(client.clone())
                    {
                        continue;
                    }
                    commands.spawn((
                        Operation::bundle("dx.repository.scan").unwrap().running(),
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
