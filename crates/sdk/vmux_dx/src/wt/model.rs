use std::fmt;
use std::path::PathBuf;

use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Component, Clone, Debug, PartialEq, Eq)]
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
pub struct WorktreeCreateSpec {
    pub root: PathBuf,
    pub name: String,
    pub branch: String,
    pub base_ref: String,
    pub json: bool,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct WorktreeListSpec {
    pub root: PathBuf,
    pub base_ref: String,
    pub json: bool,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct WorktreeCleanSpec {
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

pub(super) struct RenderedWorktreeList(pub(super) String);

impl From<&[WorktreeJsonEntry]> for RenderedWorktreeList {
    fn from(entries: &[WorktreeJsonEntry]) -> Self {
        let mut lines = Vec::with_capacity(entries.len());
        for entry in entries {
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
        Self(lines.join("\n"))
    }
}

pub(super) struct RenderedCleanReport(pub(super) String);

impl From<&WorktreeCleanJsonReport> for RenderedCleanReport {
    fn from(payload: &WorktreeCleanJsonReport) -> Self {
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
        Self(lines.join("\n"))
    }
}
