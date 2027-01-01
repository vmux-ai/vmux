use std::env;
use std::error::Error;
use std::mem;
use std::path::{Path, PathBuf};

use super::{BranchName, DirtyState, HeadCommit, MergeStatus, WorktreeLockState, WorktreePath};
use crate::Result;
use crate::environment::{CommandSpec, Environment};
use std::process::Command;

struct PorcelainEntry {
    path: PathBuf,
    head: String,
    branch: Option<String>,
    locked: bool,
    primary: bool,
}

struct PorcelainWorktrees(Vec<PorcelainEntry>);

impl TryFrom<(&Path, &Environment)> for PorcelainWorktrees {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((root, env): (&Path, &Environment)) -> Result<Self> {
        let mut command = Command::from(CommandSpec(&env, "git", root));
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
                    head: mem::take(&mut head),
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
        let mut command = Command::from(CommandSpec(&env, "git", worktree));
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
        let mut command = Command::from(CommandSpec(&env, "git", root));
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
        let mut command = Command::from(CommandSpec(&env, "git", root));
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

pub(super) struct DiscoveredSpawn {
    pub(super) entries: Vec<(
        WorktreePath,
        BranchName,
        HeadCommit,
        DirtyState,
        MergeStatus,
        WorktreeLockState,
    )>,
}

impl TryFrom<(&Path, &str)> for DiscoveredSpawn {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((root, base_ref): (&Path, &str)) -> Result<Self> {
        let env = Environment::default();
        let porcelain = PorcelainWorktrees::try_from((root, &env))?.0;
        let base_present = BaseCommitPresent::from((root, &env, base_ref)).0;
        let current_dir = env::current_dir()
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
