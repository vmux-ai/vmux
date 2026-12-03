use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::core::repository::GitCommand;

use super::CheckoutInfo;
use super::info::{MainWorktreeRoot, RepoInfo};

pub(crate) struct SubmoduleCheckout {
    relative: PathBuf,
    root: PathBuf,
    branch: String,
    base: BaseRef,
}

impl SubmoduleCheckout {
    pub(crate) fn list(checkout: &Path) -> Vec<Self> {
        let Ok((output, _, true)) =
            GitCommand::read_bytes(checkout, &["ls-files", "--stage", "-z"])
        else {
            return Vec::new();
        };
        let mut submodules = Vec::new();
        for record in output.split(|byte| *byte == 0) {
            let Some(record) = record.strip_prefix(b"160000 ") else {
                continue;
            };
            let Some(separator) = record.iter().position(|byte| *byte == b'\t') else {
                continue;
            };
            let relative = PathBuf::from(OsString::from_vec(record[separator + 1..].to_vec()));
            let root = checkout.join(&relative);
            let Ok(submodule) = CheckoutInfo::try_from(root.as_path()) else {
                continue;
            };
            let Ok(canonical_root) = root.canonicalize() else {
                continue;
            };
            if submodule.root != canonical_root {
                continue;
            }
            let Ok((branch, _, true)) =
                GitCommand::run(&root, &["symbolic-ref", "--quiet", "--short", "HEAD"])
            else {
                continue;
            };
            let branch = branch.trim();
            let Some(base) = BaseRef::resolve(&root) else {
                continue;
            };
            if !branch.is_empty() {
                submodules.push(Self {
                    relative,
                    root,
                    branch: branch.to_string(),
                    base,
                });
            }
        }
        submodules
    }

    pub(crate) fn relative(&self) -> &Path {
        &self.relative
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn branch(&self) -> &str {
        &self.branch
    }

    fn base(&self) -> &BaseRef {
        &self.base
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchHolder {
    pub branch: String,
    pub checkout: Option<PathBuf>,
    pub change: BranchChange,
}

impl BranchHolder {
    pub fn checkout_path(&self) -> String {
        let Some(path) = &self.checkout else {
            return String::new();
        };
        path.to_string_lossy().into_owned()
    }

    pub fn checkout_label(&self) -> String {
        let Some(path) = &self.checkout else {
            return String::new();
        };
        let Some(name) = path.file_name() else {
            return String::new();
        };
        name.to_string_lossy().into_owned()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BranchChange {
    pub changed_files: u32,
    pub insertions: u32,
    pub deletions: u32,
}

impl BranchChange {
    pub(crate) fn for_branch(root: &Path, checkout: &Path, branch: &str) -> Self {
        let Some(base) = BaseRef::resolve(root) else {
            return Self::default();
        };
        Self::against(root, &base, checkout, branch)
    }

    fn against(root: &Path, base: &BaseRef, checkout: &Path, branch: &str) -> Self {
        let head = format!("refs/heads/{branch}");
        let Ok((merge_base, _, true)) =
            GitCommand::run(root, &["merge-base", &head, base.as_str()])
        else {
            return Self::default();
        };
        let submodules = SubmoduleCheckout::list(checkout);
        let mut args = vec![
            "diff".to_string(),
            "--numstat".to_string(),
            merge_base.trim().to_string(),
        ];
        if !submodules.is_empty() {
            args.push("--".to_string());
            args.push(".".to_string());
            for submodule in &submodules {
                args.push(format!(
                    ":(exclude,literal){}",
                    submodule.relative().to_string_lossy()
                ));
            }
        }
        let args = args.iter().map(String::as_str).collect::<Vec<_>>();
        let Ok((numstat, _, true)) = GitCommand::run(checkout, &args) else {
            return Self::default();
        };
        let mut change = Self::summed(&numstat);
        for submodule in submodules {
            let nested = Self::against(
                submodule.root(),
                submodule.base(),
                submodule.root(),
                submodule.branch(),
            );
            change.changed_files = change.changed_files.saturating_add(nested.changed_files);
            change.insertions = change.insertions.saturating_add(nested.insertions);
            change.deletions = change.deletions.saturating_add(nested.deletions);
        }
        change
    }

    pub(super) fn summed(numstat: &str) -> Self {
        let mut total = Self::default();
        for line in numstat.lines() {
            let mut fields = line.split('\t');
            let Some(added) = fields.next() else {
                continue;
            };
            let Some(removed) = fields.next() else {
                continue;
            };
            total.changed_files += 1;
            total.insertions += added.parse::<u32>().unwrap_or_default();
            total.deletions += removed.parse::<u32>().unwrap_or_default();
        }
        total
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BaseRef(String);

impl BaseRef {
    const FALLBACKS: &'static [&'static str] = &[
        "refs/remotes/origin/main",
        "refs/remotes/origin/master",
        "refs/heads/main",
        "refs/heads/master",
    ];

    pub fn resolve(root: &Path) -> Option<Self> {
        let current = Self::current(root);
        match current {
            Some(current) => Self::resolve_for(root, &current),
            None => Self::default(root),
        }
    }

    pub fn resolve_for(root: &Path, reference: &str) -> Option<Self> {
        let default = Self::default(root);
        let branch = Self::branch_name(reference);
        if !branch.is_empty() {
            if let Some(configured) = Self::configured(root, branch)
                && configured.exists(root)
            {
                return Some(configured);
            }
            if default
                .as_ref()
                .is_some_and(|candidate| candidate.branch() == branch)
            {
                return default;
            }
        }
        default
    }

    fn branch_name(reference: &str) -> &str {
        reference
            .strip_prefix("refs/remotes/origin/")
            .or_else(|| reference.strip_prefix("refs/heads/"))
            .or_else(|| reference.strip_prefix("origin/"))
            .unwrap_or(reference)
    }

    fn default(root: &Path) -> Option<Self> {
        if let Ok((stdout, _, true)) =
            GitCommand::run(root, &["symbolic-ref", "refs/remotes/origin/HEAD"])
        {
            let name = stdout.trim();
            if !name.is_empty() {
                return Some(Self(name.to_string()));
            }
        }
        for candidate in Self::FALLBACKS {
            if let Ok((_, _, true)) =
                GitCommand::run(root, &["rev-parse", "--verify", "--quiet", candidate])
            {
                return Some(Self((*candidate).to_string()));
            }
        }
        None
    }

    fn current(root: &Path) -> Option<String> {
        let Ok((stdout, _, true)) = GitCommand::run(root, &["symbolic-ref", "--short", "HEAD"])
        else {
            return None;
        };
        let branch = stdout.trim();
        (!branch.is_empty()).then(|| branch.to_string())
    }

    fn configured(root: &Path, branch: &str) -> Option<Self> {
        let key = format!("branch.{branch}.vmux-base");
        let Ok((stdout, _, true)) = GitCommand::run(root, &["config", "--get", &key]) else {
            return None;
        };
        let reference = stdout.trim();
        (!reference.is_empty()).then(|| Self(reference.to_string()))
    }

    fn exists(&self, root: &Path) -> bool {
        GitCommand::run(root, &["rev-parse", "--verify", "--quiet", self.as_str()])
            .is_ok_and(|(_, _, ok)| ok)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn branch(&self) -> &str {
        self.0
            .strip_prefix("refs/remotes/origin/")
            .or_else(|| self.0.strip_prefix("refs/heads/"))
            .unwrap_or(&self.0)
    }
}

impl RepoInfo {
    pub fn read(dir: &Path) -> Option<Self> {
        Self::read_with_branches(dir, None)
    }

    pub(crate) fn read_with_branches(
        dir: &Path,
        cached_branches: Option<Arc<[BranchHolder]>>,
    ) -> Option<Self> {
        let identity = dir
            .canonicalize()
            .unwrap_or_else(|_| vmux_path::PathIdentity::lexical(dir).into_path_buf());
        let (status, _, ok) =
            GitCommand::read(dir, &["status", "--porcelain=v2", "--branch"]).ok()?;
        if !ok {
            return None;
        }
        let branch = status
            .lines()
            .find_map(|line| line.strip_prefix("# branch.head "))
            .filter(|branch| *branch != "(detached)")
            .unwrap_or_default()
            .to_string();
        let ahead = status
            .lines()
            .find_map(|line| line.strip_prefix("# branch.ab +"))
            .and_then(|value| value.split_once(' '))
            .and_then(|(ahead, _)| ahead.parse::<u32>().ok())
            .unwrap_or_default();
        let uncommitted = status
            .lines()
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .count() as u32;
        let (dirs, _, ok) = GitCommand::read(
            dir,
            &[
                "rev-parse",
                "--path-format=absolute",
                "--show-toplevel",
                "--git-dir",
                "--git-common-dir",
            ],
        )
        .ok()?;
        if !ok {
            return None;
        }
        let mut dirs = dirs.lines().map(PathBuf::from);
        let repo_root = dirs.next()?;
        let git_dir = dirs.next()?;
        let common_dir = dirs.next()?;
        let worktrees = common_dir.join("worktrees");
        let worktrees_dir = worktrees.is_dir().then_some(worktrees);
        let name = Self::name_at(&repo_root);
        let branches = match cached_branches {
            Some(branches) => branches,
            None => CheckoutInfo::try_from(repo_root.as_path())
                .and_then(|checkout| checkout.branch_holders())
                .unwrap_or_default()
                .into(),
        };
        let base = BaseRef::resolve(&repo_root);
        let main_worktree_root = MainWorktreeRoot {
            checkout: &repo_root,
            common: &common_dir,
        }
        .resolve();
        Some(Self {
            name,
            branch,
            branches,
            base_ref: base
                .map(|base| base.branch().to_string())
                .unwrap_or_default(),
            is_worktree: git_dir != common_dir,
            uncommitted,
            ahead,
            changed_files: 0,
            insertions: 0,
            deletions: 0,
            repo_root,
            main_worktree_root,
            git_dir,
            common_dir,
            worktrees_dir,
            identity,
        })
    }
}
