use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::core::repository::{CommandOutput, CommandText};
use crate::platform::PlatformPath;

use super::CheckoutInfo;
use super::info::{MainWorktreeRoot, RepoInfo, RepoName};

const BASE_REF_FALLBACKS: &[&str] = &[
    "refs/remotes/origin/main",
    "refs/remotes/origin/master",
    "refs/heads/main",
    "refs/heads/master",
];

pub(crate) struct SubmoduleCheckout {
    pub(crate) relative: PathBuf,
    pub(crate) root: PathBuf,
    pub(crate) branch: String,
    base: BaseRef,
}

pub(crate) struct SubmoduleCheckouts(pub(crate) Vec<SubmoduleCheckout>);

impl From<&Path> for SubmoduleCheckouts {
    fn from(checkout: &Path) -> Self {
        let Ok(CommandOutput(output)) =
            CommandOutput::try_from((checkout, ["ls-files", "--stage", "-z"].as_slice()))
        else {
            return Self(Vec::new());
        };
        if !output.status.success() {
            return Self(Vec::new());
        }
        let mut submodules = Vec::new();
        for record in output.stdout.split(|byte| *byte == 0) {
            let Some(record) = record.strip_prefix(b"160000 ") else {
                continue;
            };
            let Some(separator) = record.iter().position(|byte| *byte == b'\t') else {
                continue;
            };
            let relative = PlatformPath::from(&record[separator + 1..]).0;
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
            let Ok(CommandText((branch, _, true))) = CommandText::try_from((
                root.as_path(),
                ["symbolic-ref", "--quiet", "--short", "HEAD"].as_slice(),
            )) else {
                continue;
            };
            let branch = branch.trim();
            let Ok(base) = BaseRef::try_from(root.as_path()) else {
                continue;
            };
            if !branch.is_empty() {
                submodules.push(SubmoduleCheckout {
                    relative,
                    root,
                    branch: branch.to_string(),
                    base,
                });
            }
        }
        Self(submodules)
    }
}

#[cfg(test)]
impl SubmoduleCheckout {
    pub(crate) fn list(checkout: &Path) -> Vec<Self> {
        SubmoduleCheckouts::from(checkout).0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BranchHolder {
    pub branch: String,
    pub checkout: Option<PathBuf>,
    pub change: BranchChange,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BranchChange {
    pub changed_files: u32,
    pub insertions: u32,
    pub deletions: u32,
}

impl From<&str> for BranchChange {
    fn from(numstat: &str) -> Self {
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

struct BranchDiffChange(BranchChange);

impl From<(&Path, &BaseRef, &Path, &str)> for BranchDiffChange {
    fn from((root, base, checkout, branch): (&Path, &BaseRef, &Path, &str)) -> Self {
        let head = format!("refs/heads/{branch}");
        let Ok(CommandText((merge_base, _, true))) =
            CommandText::try_from((root, ["merge-base", &head, base.as_ref()].as_slice()))
        else {
            return Self(BranchChange::default());
        };
        let submodules = SubmoduleCheckouts::from(checkout).0;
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
                    submodule.relative.to_string_lossy()
                ));
            }
        }
        let args = args.iter().map(String::as_str).collect::<Vec<_>>();
        let Ok(CommandText((numstat, _, true))) =
            CommandText::try_from((checkout, args.as_slice()))
        else {
            return Self(BranchChange::default());
        };
        let mut change = BranchChange::from(numstat.as_str());
        for submodule in submodules {
            let nested = Self::from((
                submodule.root.as_path(),
                &submodule.base,
                submodule.root.as_path(),
                submodule.branch.as_str(),
            ))
            .0;
            change.changed_files = change.changed_files.saturating_add(nested.changed_files);
            change.insertions = change.insertions.saturating_add(nested.insertions);
            change.deletions = change.deletions.saturating_add(nested.deletions);
        }
        Self(change)
    }
}

impl From<(&Path, &Path, &str)> for BranchChange {
    fn from((root, checkout, branch): (&Path, &Path, &str)) -> Self {
        let Ok(base) = BaseRef::try_from(root) else {
            return Self::default();
        };
        BranchDiffChange::from((root, &base, checkout, branch)).0
    }
}

#[cfg(test)]
impl BranchChange {
    pub(super) fn summed(numstat: &str) -> Self {
        Self::from(numstat)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BaseRef(pub String);

struct DefaultBaseRef(Option<BaseRef>);

impl From<&Path> for DefaultBaseRef {
    fn from(root: &Path) -> Self {
        if let Ok(CommandText((stdout, _, true))) = CommandText::try_from((
            root,
            ["symbolic-ref", "refs/remotes/origin/HEAD"].as_slice(),
        )) {
            let name = stdout.trim();
            if !name.is_empty() {
                return Self(Some(BaseRef(name.to_string())));
            }
        }
        for candidate in BASE_REF_FALLBACKS {
            if let Ok(CommandText((_, _, true))) = CommandText::try_from((
                root,
                ["rev-parse", "--verify", "--quiet", candidate].as_slice(),
            )) {
                return Self(Some(BaseRef((*candidate).to_string())));
            }
        }
        Self(None)
    }
}

impl TryFrom<&Path> for BaseRef {
    type Error = ();

    fn try_from(root: &Path) -> Result<Self, Self::Error> {
        let current = CommandText::try_from((root, ["symbolic-ref", "--short", "HEAD"].as_slice()))
            .ok()
            .filter(|CommandText((_, _, ok))| *ok)
            .map(|CommandText((stdout, _, _))| stdout.trim().to_string())
            .filter(|branch| !branch.is_empty());
        match current {
            Some(current) => Self::try_from((root, current.as_str())),
            None => DefaultBaseRef::from(root).0.ok_or(()),
        }
    }
}

impl TryFrom<(&Path, &str)> for BaseRef {
    type Error = ();

    fn try_from((root, reference): (&Path, &str)) -> Result<Self, Self::Error> {
        let default = DefaultBaseRef::from(root).0;
        let branch = reference
            .strip_prefix("refs/remotes/origin/")
            .or_else(|| reference.strip_prefix("refs/heads/"))
            .or_else(|| reference.strip_prefix("origin/"))
            .unwrap_or(reference);
        if !branch.is_empty() {
            let key = format!("branch.{branch}.vmux-base");
            if let Ok(CommandText((stdout, _, true))) =
                CommandText::try_from((root, ["config", "--get", &key].as_slice()))
            {
                let configured = stdout.trim();
                if !configured.is_empty()
                    && CommandText::try_from((
                        root,
                        ["rev-parse", "--verify", "--quiet", configured].as_slice(),
                    ))
                    .is_ok_and(|CommandText((_, _, ok))| ok)
                {
                    return Ok(Self(configured.to_string()));
                }
            }
            if default
                .as_ref()
                .is_some_and(|candidate| String::from(candidate) == branch)
            {
                return default.ok_or(());
            }
        }
        default.ok_or(())
    }
}

impl AsRef<str> for BaseRef {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl From<&BaseRef> for String {
    fn from(reference: &BaseRef) -> Self {
        reference
            .0
            .strip_prefix("refs/remotes/origin/")
            .or_else(|| reference.0.strip_prefix("refs/heads/"))
            .unwrap_or(&reference.0)
            .to_string()
    }
}

impl TryFrom<&Path> for RepoInfo {
    type Error = ();

    fn try_from(dir: &Path) -> Result<Self, Self::Error> {
        Self::try_from((dir, None))
    }
}

impl TryFrom<(&Path, Option<Arc<[BranchHolder]>>)> for RepoInfo {
    type Error = ();

    fn try_from(
        (dir, cached_branches): (&Path, Option<Arc<[BranchHolder]>>),
    ) -> Result<Self, Self::Error> {
        let identity = dir.canonicalize().unwrap_or_else(|_| {
            PathBuf::from(vmux_path::PathIdentity::from(vmux_path::LexicalPath(dir)))
        });
        let (status, _, ok) = CommandText::from(
            CommandOutput::try_from((dir, ["status", "--porcelain=v2", "--branch"].as_slice()))
                .map_err(|_| ())?,
        )
        .0;
        if !ok {
            return Err(());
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
        let (dirs, _, ok) = CommandText::from(
            CommandOutput::try_from((
                dir,
                [
                    "rev-parse",
                    "--path-format=absolute",
                    "--show-toplevel",
                    "--git-dir",
                    "--git-common-dir",
                ]
                .as_slice(),
            ))
            .map_err(|_| ())?,
        )
        .0;
        if !ok {
            return Err(());
        }
        let mut dirs = dirs.lines().map(PathBuf::from);
        let (repo_root, git_dir, common_dir) = (
            dirs.next().ok_or(())?,
            dirs.next().ok_or(())?,
            dirs.next().ok_or(())?,
        );
        let worktrees = common_dir.join("worktrees");
        let worktrees_dir = worktrees.is_dir().then_some(worktrees);
        let branches = cached_branches.unwrap_or_else(|| {
            CheckoutInfo::try_from(repo_root.as_path())
                .and_then(|checkout| Vec::<BranchHolder>::try_from(&checkout))
                .unwrap_or_default()
                .into()
        });
        let main_worktree_root = PathBuf::from(MainWorktreeRoot {
            checkout: &repo_root,
            common: &common_dir,
        });
        Ok(Self {
            name: RepoName::from(repo_root.as_path()).0,
            branch,
            branches,
            base_ref: BaseRef::try_from(repo_root.as_path())
                .map(|base| String::from(&base))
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
