use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::Order;
use vmux_ecs::cli::CliOutcome;

use super::{
    BranchName, CleanDisposition, DirtyState, HeadCommit, ManagedWorktree, MergeStatus,
    WorktreeCleanPlanned, WorktreeCleanRequest, WorktreeDiscovered, WorktreeListRequest,
    WorktreeLockState, WorktreePath, WorktreeSet,
};
use crate::Result;
use crate::environment::Environment;

pub(super) struct InspectPlugin;

impl Plugin for InspectPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (discover_list, discover_clean).in_set(WorktreeSet::Discover),
        )
        .add_systems(Update, plan_clean.in_set(WorktreeSet::Plan));
    }
}

struct PorcelainEntry {
    path: PathBuf,
    head: String,
    branch: Option<String>,
    locked: bool,
    primary: bool,
}

struct PorcelainWorktrees(Vec<PorcelainEntry>);

impl TryFrom<(&Path, &Environment)> for PorcelainWorktrees {
    type Error = Box<dyn std::error::Error + Send + Sync>;

    fn try_from((root, env): (&Path, &Environment)) -> Result<Self> {
        let mut command = env.command("git", root);
        command.args(["worktree", "list", "--porcelain", "-z"]);
        let output = command.output()?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!("git worktree list failed: {}", stderr.trim()).into());
        }
        let text = String::from_utf8(output.stdout)?;
        let mut items = Vec::new();
        let mut path: Option<PathBuf> = None;
        let mut head = String::new();
        let mut branch: Option<String> = None;
        let mut locked = false;

        for token in text.split('\0') {
            if let Some(value) = token.strip_prefix("worktree ") {
                path = Some(PathBuf::from(value));
            } else if let Some(value) = token.strip_prefix("HEAD ") {
                head = value.chars().take(9).collect();
            } else if let Some(value) = token.strip_prefix("branch refs/heads/") {
                branch = Some(value.to_owned());
            } else if token == "locked" || token.starts_with("locked ") {
                locked = true;
            } else if token.is_empty()
                && let Some(wt_path) = path.take()
            {
                let primary = items.is_empty() || wt_path.join(".git").is_dir();
                items.push(PorcelainEntry {
                    path: wt_path,
                    head: std::mem::take(&mut head),
                    branch: branch.take(),
                    locked,
                    primary,
                });
                locked = false;
            }
        }
        Ok(Self(items))
    }
}

struct ProbedDirtyState(DirtyState);

impl From<(&Path, &Environment)> for ProbedDirtyState {
    fn from((worktree, env): (&Path, &Environment)) -> Self {
        let mut command = env.command("git", worktree);
        command.args(["status", "--porcelain=v1", "-z"]);
        match command.output() {
            Ok(output) if output.status.success() => {
                if output.stdout.is_empty() {
                    Self(DirtyState::Clean)
                } else {
                    Self(DirtyState::Dirty)
                }
            }
            _ => Self(DirtyState::Dirty),
        }
    }
}

struct BaseCommitPresent(bool);

impl From<(&Path, &Environment, &str)> for BaseCommitPresent {
    fn from((root, env, base_ref): (&Path, &Environment, &str)) -> Self {
        let mut command = env.command("git", root);
        command.args([
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{base_ref}^{{commit}}"),
        ]);
        let present = command.output().is_ok_and(|output| output.status.success());
        Self(present)
    }
}

struct ProbedMergeStatus(MergeStatus);

impl From<(&Path, &Environment, &str, bool, Option<&str>, bool)> for ProbedMergeStatus {
    fn from(
        (root, env, base_ref, base_present, branch, primary): (
            &Path,
            &Environment,
            &str,
            bool,
            Option<&str>,
            bool,
        ),
    ) -> Self {
        if primary {
            return Self(MergeStatus::Primary);
        }
        let Some(branch_name) = branch else {
            return Self(MergeStatus::Detached);
        };
        if !base_present {
            return Self(MergeStatus::Unknown);
        }
        let mut command = env.command("git", root);
        command.args([
            "merge-base",
            "--is-ancestor",
            &format!("refs/heads/{branch_name}"),
            base_ref,
        ]);
        match command.output() {
            Ok(output) if output.status.code() == Some(0) => Self(MergeStatus::Merged),
            Ok(output) if output.status.code() == Some(1) => Self(MergeStatus::Unmerged),
            _ => Self(MergeStatus::Unknown),
        }
    }
}

struct DiscoveredSpawn {
    entries: Vec<(
        WorktreePath,
        BranchName,
        HeadCommit,
        DirtyState,
        MergeStatus,
        WorktreeLockState,
    )>,
}

impl TryFrom<(&Path, &str)> for DiscoveredSpawn {
    type Error = Box<dyn std::error::Error + Send + Sync>;

    fn try_from((root, base_ref): (&Path, &str)) -> Result<Self> {
        let env = Environment::current();
        let porcelain = PorcelainWorktrees::try_from((root, &env))?.0;
        let base_present = BaseCommitPresent::from((root, &env, base_ref)).0;
        let current_dir = std::env::current_dir()
            .ok()
            .and_then(|path| path.canonicalize().ok());
        let mut entries = Vec::with_capacity(porcelain.len());
        for entry in porcelain {
            let canonical_path = entry
                .path
                .canonicalize()
                .unwrap_or_else(|_| entry.path.clone());
            let current = current_dir
                .as_ref()
                .is_some_and(|cwd| cwd.starts_with(&canonical_path));
            let dirty = ProbedDirtyState::from((canonical_path.as_path(), &env)).0;
            let merge = ProbedMergeStatus::from((
                root,
                &env,
                base_ref,
                base_present,
                entry.branch.as_deref(),
                entry.primary,
            ))
            .0;
            entries.push((
                WorktreePath(canonical_path),
                BranchName(entry.branch),
                HeadCommit(entry.head),
                dirty,
                merge,
                WorktreeLockState {
                    locked: entry.locked,
                    current,
                    primary: entry.primary,
                },
            ));
        }
        Ok(Self { entries })
    }
}

fn discover_list(
    requests: Query<
        '_,
        '_,
        (Entity, &'static WorktreeListRequest),
        (Without<WorktreeDiscovered>, Without<CliOutcome>),
    >,
    mut commands: Commands,
) {
    for (entity, request) in &requests {
        match DiscoveredSpawn::try_from((request.root.as_path(), request.base_ref.as_str())) {
            Ok(discovered) => {
                for (index, item) in discovered.entries.into_iter().enumerate() {
                    commands.spawn((
                        ManagedWorktree,
                        ChildOf(entity),
                        Order(index as u32),
                        item.0,
                        item.1,
                        item.2,
                        item.3,
                        item.4,
                        item.5,
                    ));
                }
                commands.entity(entity).insert(WorktreeDiscovered);
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(CliOutcome(Err(error.to_string())));
            }
        }
    }
}

fn discover_clean(
    requests: Query<
        '_,
        '_,
        (Entity, &'static WorktreeCleanRequest),
        (Without<WorktreeDiscovered>, Without<CliOutcome>),
    >,
    mut commands: Commands,
) {
    for (entity, request) in &requests {
        match DiscoveredSpawn::try_from((request.root.as_path(), request.base_ref.as_str())) {
            Ok(discovered) => {
                for (index, item) in discovered.entries.into_iter().enumerate() {
                    commands.spawn((
                        ManagedWorktree,
                        ChildOf(entity),
                        Order(index as u32),
                        item.0,
                        item.1,
                        item.2,
                        item.3,
                        item.4,
                        item.5,
                    ));
                }
                commands.entity(entity).insert(WorktreeDiscovered);
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(CliOutcome(Err(error.to_string())));
            }
        }
    }
}

fn plan_clean(
    requests: Query<
        '_,
        '_,
        Entity,
        (
            With<WorktreeCleanRequest>,
            With<WorktreeDiscovered>,
            Without<WorktreeCleanPlanned>,
            Without<CliOutcome>,
        ),
    >,
    worktrees: Query<
        '_,
        '_,
        (
            Entity,
            &'static ChildOf,
            &'static DirtyState,
            &'static MergeStatus,
            &'static WorktreeLockState,
        ),
        (With<ManagedWorktree>, Without<CleanDisposition>),
    >,
    mut commands: Commands,
) {
    for request_entity in &requests {
        for (wt_entity, parent, dirty, merge, lock) in &worktrees {
            if parent.parent() != request_entity {
                continue;
            }
            let (eligible, reason) = if lock.primary || *merge == MergeStatus::Primary {
                (false, "primary checkout")
            } else if lock.current {
                (false, "active current worktree")
            } else if lock.locked {
                (false, "locked worktree")
            } else if *dirty == DirtyState::Dirty {
                (false, "dirty working tree")
            } else {
                match merge {
                    MergeStatus::Merged => (true, "clean and merged"),
                    MergeStatus::Unmerged => (false, "unmerged branch"),
                    MergeStatus::Detached => (false, "detached HEAD"),
                    MergeStatus::Unknown => (false, "unknown merge status"),
                    MergeStatus::Primary => (false, "primary checkout"),
                }
            };
            commands.entity(wt_entity).insert(CleanDisposition {
                eligible,
                removed: false,
                reason: reason.to_owned(),
            });
        }
        commands.entity(request_entity).insert(WorktreeCleanPlanned);
    }
}
