use std::env;
use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::Order;
use vmux_ecs::cli::{CliArgOsValue, CliArgValue, CliFlag, CliInvocation, CliOutcome};

use crate::Stage;
use inspect::DiscoveredSpawn;

pub use model::{
    BranchName, CleanDisposition, DirtyState, HeadCommit, ManagedWorktree, MergeStatus,
    WorktreeCleanJsonEntry, WorktreeCleanJsonReport, WorktreeCleanPlanned, WorktreeCleanSpec,
    WorktreeCreateSpec, WorktreeDiscovered, WorktreeExecuted, WorktreeHome, WorktreeJsonEntry,
    WorktreeListSpec, WorktreeLockState, WorktreeParsed, WorktreePath, WorktreeReportOutput,
};
use model::{RenderedCleanReport, RenderedWorktreeList};

mod inspect;
mod model;
mod operations;
#[cfg(test)]
mod tests;

pub struct WorktreePlugin;

impl Plugin for WorktreePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(operations::OperationsPlugin)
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
                (discover_list, discover_clean).in_set(WorktreeSet::Discover),
            )
            .add_systems(Update, plan_clean.in_set(WorktreeSet::Plan))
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
            .map_or_else(env::current_dir, Ok)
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
                    WorktreeCreateSpec {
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
                    WorktreeListSpec {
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
                    WorktreeCleanSpec {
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

fn discover_list(
    requests: Query<
        '_,
        '_,
        (Entity, &'static WorktreeListSpec),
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
        (Entity, &'static WorktreeCleanSpec),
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
            With<WorktreeCleanSpec>,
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

fn report_create(
    requests: Query<
        '_,
        '_,
        (Entity, &'static WorktreeCreateSpec),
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
        (Entity, &'static WorktreeListSpec),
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
            RenderedWorktreeList::from(entries.as_slice()).0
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
        (Entity, &'static WorktreeCleanSpec),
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
            RenderedCleanReport::from(&payload).0
        };
        println!("{rendered}");
        commands
            .entity(entity)
            .insert((WorktreeReportOutput(rendered), CliOutcome(Ok(0))));
    }
}
