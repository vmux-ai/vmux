use std::path::{Path, PathBuf};
use std::process::Command;

use bevy_ecs::prelude::Component;
use vmux_job::Job;
use vmux_job::blocking::Lane;

use crate::execution::Failure;

#[derive(Component, Clone)]
pub(crate) struct InspectCockpit {
    pub root: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CockpitFacts {
    pub worktrees: Vec<(String, Option<String>, PathBuf, bool, bool)>,
    pub free_bytes: Option<u64>,
}

impl Job for InspectCockpit {
    type Output = Result<CockpitFacts, Failure>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run(self) -> Self::Output {
        if vmux_job::blocking::BlockingCancellation::canceled() {
            return Err(Failure::interrupted(15));
        }
        let worktrees = Self::discover_worktrees(&self.root);
        let free_bytes = Self::free_bytes(&self.root);
        Ok(CockpitFacts {
            worktrees,
            free_bytes,
        })
    }
}

impl InspectCockpit {
    fn discover_worktrees(root: &Path) -> Vec<(String, Option<String>, PathBuf, bool, bool)> {
        let canonical = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
        let output = match Command::new("git")
            .arg("-C")
            .arg(&canonical)
            .args(["worktree", "list", "--porcelain", "-z"])
            .output()
        {
            Ok(output) if output.status.success() => output,
            _ => return Vec::new(),
        };
        let Ok(text) = std::str::from_utf8(&output.stdout) else {
            return Vec::new();
        };
        let mut items = Vec::new();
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
                let dirty = Self::is_dirty(&wt_canon);
                items.push((display, branch_arg, wt_canon, false, dirty));
                if items.len() >= 32 {
                    break;
                }
            }
        }
        Self::mark_current_worktree(&mut items, &canonical);
        items
    }

    pub(super) fn mark_current_worktree(
        items: &mut [(String, Option<String>, PathBuf, bool, bool)],
        canonical: &Path,
    ) {
        let mut best: Option<(usize, usize)> = None;
        for (index, (_, _, wt_path, current, _)) in items.iter_mut().enumerate() {
            *current = false;
            if canonical.starts_with(wt_path.as_path()) {
                let score = wt_path.as_os_str().len();
                if best.is_none_or(|(_, best_score)| score > best_score) {
                    best = Some((index, score));
                }
            }
        }
        if let Some((index, _)) = best {
            items[index].3 = true;
        }
    }

    fn is_dirty(path: &Path) -> bool {
        Command::new("git")
            .arg("-C")
            .arg(path)
            .args(["status", "--porcelain", "--untracked-files=no"])
            .output()
            .is_ok_and(|output| output.status.success() && !output.stdout.is_empty())
    }

    fn free_bytes(path: &Path) -> Option<u64> {
        let output = Command::new("df").args(["-Pk"]).arg(path).output().ok()?;
        if !output.status.success() {
            return None;
        }
        let text = std::str::from_utf8(&output.stdout).ok()?;
        let line = text.lines().nth(1)?;
        let blocks = line.split_whitespace().nth(3)?.parse::<u64>().ok()?;
        blocks.checked_mul(1024)
    }
}
