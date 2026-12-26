use std::fmt;
use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use vmux_ecs::Order;
use vmux_ecs::cli::{CliArgOsValue, CliArgValue, CliFlag, CliInvocation, CliOutcome};

use crate::Stage;

mod inspect;
mod operations;
#[cfg(test)]
mod tests;

pub struct WorktreePlugin;

impl Plugin for WorktreePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((inspect::InspectPlugin, operations::OperationsPlugin))
            .configure_sets(
                Update,
                (
                    WorktreeSet::Parse,
                    WorktreeSet::Discover,
                    WorktreeSet::Plan,
                    WorktreeSet::Execute,
                    WorktreeSet::Report,
                )
                    .chain()
                    .before(Stage::Initialize),
            )
            .add_systems(Update, parse.in_set(WorktreeSet::Parse))
            .add_systems(
                Update,
                (report_create, report_list, report_clean).in_set(WorktreeSet::Report),
            );
    }
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum WorktreeSet {
    Parse,
    Discover,
    Plan,
    Execute,
    Report,
}

#[derive(Resource, Clone, Debug, PartialEq, Eq)]
pub struct WorktreeHome(pub PathBuf);

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct ManagedWorktree;

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct WorktreePath(pub PathBuf);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct BranchName(pub Option<String>);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct HeadCommit(pub String);

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MergeStatus {
    Primary,
    Merged,
    Unmerged,
    Detached,
    Unknown,
}

impl fmt::Display for MergeStatus {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            Self::Primary => "primary",
            Self::Merged => "merged",
            Self::Unmerged => "unmerged",
            Self::Detached => "detached",
            Self::Unknown => "unknown",
        };
        formatter.write_str(label)
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DirtyState {
    Clean,
    Dirty,
}

impl fmt::Display for DirtyState {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            Self::Clean => "clean",
            Self::Dirty => "dirty",
        };
        formatter.write_str(label)
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorktreeLockState {
    pub locked: bool,
    pub current: bool,
    pub primary: bool,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct CleanDisposition {
    pub eligible: bool,
    pub removed: bool,
    pub reason: String,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct WorktreeCreateRequest {
    pub root: PathBuf,
    pub name: String,
    pub branch: String,
    pub base_ref: String,
    pub json: bool,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct WorktreeListRequest {
    pub root: PathBuf,
    pub base_ref: String,
    pub json: bool,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct WorktreeCleanRequest {
    pub root: PathBuf,
    pub base_ref: String,
    pub apply: bool,
    pub json: bool,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct WorktreeParsed;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct WorktreeDiscovered;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct WorktreeCleanPlanned;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct WorktreeExecuted;

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct WorktreeReportOutput(pub String);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeJsonEntry {
    pub path: String,
    pub branch: Option<String>,
    pub head: String,
    pub dirty: DirtyState,
    pub merge: MergeStatus,
    pub locked: bool,
    pub current: bool,
    pub primary: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeCleanJsonEntry {
    pub path: String,
    pub branch: Option<String>,
    pub head: String,
    pub dirty: DirtyState,
    pub merge: MergeStatus,
    pub eligible: bool,
    pub removed: bool,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeCleanJsonReport {
    pub dry_run: bool,
    pub base_ref: String,
    pub removed_count: usize,
    pub eligible_count: usize,
    pub preserved_count: usize,
    pub worktrees: Vec<WorktreeCleanJsonEntry>,
}

fn parse(
    requests: Query<
        '_,
        '_,
        (Entity, &'static CliInvocation),
        (Without<WorktreeParsed>, Without<CliOutcome>),
    >,
    mut commands: Commands,
) {
    for (entity, invocation) in &requests {
        let kind = match invocation.command.as_str() {
            "dx.wt.new" | "dx.worktree.new" => "new",
            "dx.wt.list" | "dx.worktree.list" => "list",
            "dx.wt.clean" | "dx.worktree.clean" => "clean",
            _ => continue,
        };
        let root = match CliArgOsValue::from((invocation, "root"))
            .0
            .map(PathBuf::from)
            .map_or_else(std::env::current_dir, Ok)
        {
            Ok(root) => root,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(CliOutcome(Err(error.to_string())));
                continue;
            }
        };
        let json = CliFlag::from((invocation, "json")).0;
        let base_ref = CliArgValue::from((invocation, "base"))
            .0
            .unwrap_or("origin/main")
            .to_owned();
        match kind {
            "new" => {
                let Some(name) = CliArgValue::from((invocation, "name")).0 else {
                    commands
                        .entity(entity)
                        .insert(CliOutcome(Err("Missing worktree name".into())));
                    continue;
                };
                let branch = CliArgValue::from((invocation, "branch"))
                    .0
                    .unwrap_or(name)
                    .to_owned();
                commands.entity(entity).insert((
                    WorktreeParsed,
                    WorktreeCreateRequest {
                        root,
                        name: name.to_owned(),
                        branch,
                        base_ref,
                        json,
                    },
                ));
            }
            "list" => {
                commands.entity(entity).insert((
                    WorktreeParsed,
                    WorktreeListRequest {
                        root,
                        base_ref,
                        json,
                    },
                ));
            }
            "clean" => {
                let apply = CliFlag::from((invocation, "apply")).0;
                commands.entity(entity).insert((
                    WorktreeParsed,
                    WorktreeCleanRequest {
                        root,
                        base_ref,
                        apply,
                        json,
                    },
                ));
            }
            _ => {}
        }
    }
}

fn report_create(
    requests: Query<
        '_,
        '_,
        (Entity, &'static WorktreeCreateRequest),
        (With<WorktreeExecuted>, Without<CliOutcome>),
    >,
    worktrees: Query<
        '_,
        '_,
        (
            &'static ChildOf,
            &'static Order,
            &'static WorktreePath,
            &'static BranchName,
            &'static HeadCommit,
            &'static DirtyState,
            &'static MergeStatus,
            &'static WorktreeLockState,
        ),
        With<ManagedWorktree>,
    >,
    mut commands: Commands,
) {
    for (entity, request) in &requests {
        let Some((_, _, path, branch, head, dirty, merge, lock)) = worktrees
            .iter()
            .find(|(parent, _, _, _, _, _, _, _)| parent.parent() == entity)
        else {
            continue;
        };
        let entry = WorktreeJsonEntry {
            path: path.0.display().to_string(),
            branch: branch.0.clone(),
            head: head.0.clone(),
            dirty: *dirty,
            merge: *merge,
            locked: lock.locked,
            current: lock.current,
            primary: lock.primary,
        };
        let rendered = if request.json {
            match serde_json::to_string_pretty(&entry) {
                Ok(text) => text,
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(CliOutcome(Err(error.to_string())));
                    continue;
                }
            }
        } else {
            format!(
                "Created worktree {} (branch {}, HEAD {}, hooks installed)",
                entry.path,
                entry.branch.as_deref().unwrap_or("(detached)"),
                entry.head
            )
        };
        println!("{rendered}");
        commands
            .entity(entity)
            .insert((WorktreeReportOutput(rendered), CliOutcome(Ok(0))));
    }
}

fn report_list(
    requests: Query<
        '_,
        '_,
        (Entity, &'static WorktreeListRequest),
        (With<WorktreeDiscovered>, Without<CliOutcome>),
    >,
    worktrees: Query<
        '_,
        '_,
        (
            &'static ChildOf,
            &'static Order,
            &'static WorktreePath,
            &'static BranchName,
            &'static HeadCommit,
            &'static DirtyState,
            &'static MergeStatus,
            &'static WorktreeLockState,
        ),
        With<ManagedWorktree>,
    >,
    mut commands: Commands,
) {
    for (entity, request) in &requests {
        let mut owned: Vec<_> = worktrees
            .iter()
            .filter(|(parent, _, _, _, _, _, _, _)| parent.parent() == entity)
            .collect();
        owned.sort_by_key(|(_, order, _, _, _, _, _, _)| order.0);

        let entries: Vec<WorktreeJsonEntry> = owned
            .into_iter()
            .map(
                |(_, _, path, branch, head, dirty, merge, lock)| WorktreeJsonEntry {
                    path: path.0.display().to_string(),
                    branch: branch.0.clone(),
                    head: head.0.clone(),
                    dirty: *dirty,
                    merge: *merge,
                    locked: lock.locked,
                    current: lock.current,
                    primary: lock.primary,
                },
            )
            .collect();

        let rendered = if request.json {
            match serde_json::to_string_pretty(&entries) {
                Ok(text) => text,
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(CliOutcome(Err(error.to_string())));
                    continue;
                }
            }
        } else {
            let mut lines = Vec::with_capacity(entries.len());
            for entry in &entries {
                let branch = entry.branch.as_deref().unwrap_or("(detached)");
                let lock_tag = if entry.locked { " [locked]" } else { "" };
                lines.push(format!(
                    "{:<10} {:<28} {:<6} {:<9} {}{}",
                    entry.head,
                    branch,
                    entry.dirty.to_string(),
                    entry.merge.to_string(),
                    entry.path,
                    lock_tag
                ));
            }
            lines.join("\n")
        };
        println!("{rendered}");
        commands
            .entity(entity)
            .insert((WorktreeReportOutput(rendered), CliOutcome(Ok(0))));
    }
}

fn report_clean(
    requests: Query<
        '_,
        '_,
        (Entity, &'static WorktreeCleanRequest),
        (With<WorktreeExecuted>, Without<CliOutcome>),
    >,
    worktrees: Query<
        '_,
        '_,
        (
            &'static ChildOf,
            &'static Order,
            &'static WorktreePath,
            &'static BranchName,
            &'static HeadCommit,
            &'static DirtyState,
            &'static MergeStatus,
            &'static CleanDisposition,
        ),
        With<ManagedWorktree>,
    >,
    mut commands: Commands,
) {
    for (entity, request) in &requests {
        let mut owned: Vec<_> = worktrees
            .iter()
            .filter(|(parent, _, _, _, _, _, _, _)| parent.parent() == entity)
            .collect();
        owned.sort_by_key(|(_, order, _, _, _, _, _, _)| order.0);

        let mut entries = Vec::with_capacity(owned.len());
        let (mut removed_count, mut eligible_count, mut preserved_count) = (0usize, 0usize, 0usize);
        for (_, _, path, branch, head, dirty, merge, disp) in owned {
            if disp.eligible {
                eligible_count += 1;
            } else {
                preserved_count += 1;
            }
            if disp.removed {
                removed_count += 1;
            }
            entries.push(WorktreeCleanJsonEntry {
                path: path.0.display().to_string(),
                branch: branch.0.clone(),
                head: head.0.clone(),
                dirty: *dirty,
                merge: *merge,
                eligible: disp.eligible,
                removed: disp.removed,
                reason: disp.reason.clone(),
            });
        }

        let payload = WorktreeCleanJsonReport {
            dry_run: !request.apply,
            base_ref: request.base_ref.clone(),
            removed_count,
            eligible_count,
            preserved_count,
            worktrees: entries,
        };
        let rendered = if request.json {
            match serde_json::to_string_pretty(&payload) {
                Ok(text) => text,
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(CliOutcome(Err(error.to_string())));
                    continue;
                }
            }
        } else {
            let mut lines = Vec::new();
            let heading = if payload.dry_run {
                format!(
                    "vmux wt clean (dry-run): {} eligible, {} preserved (pass --apply to remove)",
                    payload.eligible_count, payload.preserved_count
                )
            } else {
                format!(
                    "vmux wt clean: removed {} of {} eligible, {} preserved",
                    payload.removed_count, payload.eligible_count, payload.preserved_count
                )
            };
            lines.push(heading);
            for item in &payload.worktrees {
                let tag = if item.removed {
                    "REMOVED"
                } else if item.eligible {
                    "WOULD-REMOVE"
                } else {
                    "KEEP"
                };
                lines.push(format!(
                    "  [{:<12}] {:<24} {} ({})",
                    tag,
                    item.branch.as_deref().unwrap_or("(detached)"),
                    item.path,
                    item.reason
                ));
            }
            lines.join("\n")
        };
        println!("{rendered}");
        commands
            .entity(entity)
            .insert((WorktreeReportOutput(rendered), CliOutcome(Ok(0))));
    }
}
