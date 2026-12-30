use std::path::{Path, PathBuf};
use std::process::Command;
use std::str;
use std::sync::Arc;

use bevy_ecs::prelude::{Component, Entity};
use vmux_job::CancelToken;

use crate::debug::jobs::Guard;
use crate::execution::Failure;

#[derive(Component, Clone)]
pub(crate) struct InspectCockpit {
    pub root: PathBuf,
}

#[derive(Component)]
pub(super) struct InspectParent(pub(super) Entity);

#[derive(Component)]
pub(super) struct InspectOutcome {
    pub(super) result: Result<CockpitFacts, Failure>,
    pub(super) _guard: Arc<Guard>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CockpitFacts {
    pub worktrees: Vec<(String, Option<String>, PathBuf, bool, bool)>,
    pub free_bytes: Option<u64>,
}

impl TryFrom<(InspectCockpit, CancelToken)> for CockpitFacts {
    type Error = Failure;

    fn try_from((job, cancel): (InspectCockpit, CancelToken)) -> Result<Self, Failure> {
        if cancel.is_canceled() {
            return Err(Failure::interrupted(15));
        }
        let canonical = job.root.canonicalize().unwrap_or_else(|_| job.root.clone());
        let mut worktrees = Vec::new();
        if let Ok(output) = Command::new("git")
            .arg("-C")
            .arg(&canonical)
            .args(["worktree", "list", "--porcelain", "-z"])
            .output()
            && output.status.success()
            && let Ok(text) = str::from_utf8(&output.stdout)
        {
            let mut path = None::<PathBuf>;
            let mut branch = None::<String>;
            for entry in text.split('\0') {
                if let Some(value) = entry.strip_prefix("worktree ") {
                    path = Some(PathBuf::from(value));
                } else if let Some(value) = entry.strip_prefix("branch refs/heads/") {
                    branch = Some(value.to_owned());
                } else if entry.is_empty()
                    && let Some(wt_path) = path.take()
                {
                    let wt_canon = wt_path.canonicalize().unwrap_or(wt_path);
                    let folder = wt_canon
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("worktree")
                        .to_owned();
                    let branch_arg = branch.take();
                    let display = branch_arg
                        .clone()
                        .unwrap_or_else(|| format!("detached ({folder})"));
                    let dirty = Command::new("git")
                        .arg("-C")
                        .arg(&wt_canon)
                        .args(["status", "--porcelain", "--untracked-files=no"])
                        .output()
                        .is_ok_and(|out| out.status.success() && !out.stdout.is_empty());
                    worktrees.push((display, branch_arg, wt_canon, false, dirty));
                    if worktrees.len() >= 32 {
                        break;
                    }
                }
            }
        }
        let _ = WorktreeMatcher::from((canonical.as_path(), worktrees.as_mut_slice()));
        let free_bytes = Command::new("df")
            .args(["-Pk"])
            .arg(&job.root)
            .output()
            .ok()
            .filter(|output| output.status.success())
            .and_then(|output| {
                let text = str::from_utf8(&output.stdout).ok()?;
                let line = text.lines().nth(1)?;
                let blocks = line.split_whitespace().nth(3)?.parse::<u64>().ok()?;
                blocks.checked_mul(1024)
            });
        Ok(Self {
            worktrees,
            free_bytes,
        })
    }
}

pub(super) struct WorktreeMatcher;

impl From<(&Path, &mut [(String, Option<String>, PathBuf, bool, bool)])> for WorktreeMatcher {
    fn from(
        (current_root, items): (&Path, &mut [(String, Option<String>, PathBuf, bool, bool)]),
    ) -> Self {
        let mut best: Option<(usize, usize)> = None;
        for (index, (_, _, wt_path, current, _)) in items.iter_mut().enumerate() {
            *current = false;
            if current_root.starts_with(wt_path.as_path()) {
                let score = wt_path.as_os_str().len();
                if best.is_none_or(|(_, best_score)| score > best_score) {
                    best = Some((index, score));
                }
            }
        }
        if let Some((index, _)) = best {
            items[index].3 = true;
        }
        Self
    }
}
