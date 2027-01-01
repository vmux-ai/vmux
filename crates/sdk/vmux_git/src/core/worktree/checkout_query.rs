use std::error::Error;
use std::fmt;
use std::fs::File;
use std::iter;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::core::repository::{CommandText, GitError};

use super::branches::{BranchChange, BranchHolder};
use super::{CheckoutInfo, RevParsePath};

#[derive(Clone)]
pub struct WorktreeCommand {
    pub directory: PathBuf,
    pub arguments: Vec<String>,
    pub guard: Option<Arc<File>>,
}

impl TryFrom<WorktreeCommand> for CommandText {
    type Error = GitError;

    fn try_from(command: WorktreeCommand) -> Result<Self, Self::Error> {
        let mut arguments = Vec::with_capacity(command.arguments.len());
        for argument in &command.arguments {
            arguments.push(argument.as_str());
        }
        let result = Self::try_from((command.directory.as_path(), arguments.as_slice()));
        drop(command.guard);
        result
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeInfo {
    pub path: PathBuf,
    pub branch: String,
    pub base_ref: String,
    pub repo_root: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeRegistration {
    pub path: PathBuf,
    pub branch: Option<String>,
    pub prunable: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkedCheckout(pub bool);

impl From<&Path> for LinkedCheckout {
    fn from(dir: &Path) -> Self {
        let Ok(RevParsePath(git_dir)) = RevParsePath::try_from((dir, "--git-dir", "git directory"))
        else {
            return Self(false);
        };
        let Ok(RevParsePath(common_dir)) =
            RevParsePath::try_from((dir, "--git-common-dir", "git common directory"))
        else {
            return Self(false);
        };
        Self(git_dir != common_dir)
    }
}

impl TryFrom<&CheckoutInfo> for Vec<PathBuf> {
    type Error = GitError;

    fn try_from(checkout: &CheckoutInfo) -> Result<Self, Self::Error> {
        let registrations = Vec::<WorktreeRegistration>::try_from(checkout)?;
        Ok(registrations.into_iter().map(|r| r.path).collect())
    }
}

impl TryFrom<&CheckoutInfo> for Vec<WorktreeRegistration> {
    type Error = GitError;

    fn try_from(checkout: &CheckoutInfo) -> Result<Self, Self::Error> {
        let (stdout, stderr, ok) = CommandText::try_from((
            checkout.root.as_path(),
            ["worktree", "list", "--porcelain"].as_slice(),
        ))?
        .0;
        if !ok {
            return Err(GitError::from((stdout.as_str(), stderr.as_str())));
        }
        let mut registrations = Self::new();
        let mut path = None;
        let mut branch = None;
        let mut prunable = false;
        for line in stdout.lines().chain(iter::once("")) {
            if line.is_empty() {
                if let Some(path) = path.take() {
                    registrations.push(WorktreeRegistration {
                        path,
                        branch: branch.take(),
                        prunable,
                    });
                }
                prunable = false;
            } else if let Some(value) = line.strip_prefix("worktree ") {
                let value = PathBuf::from(value);
                let normalized = if value.is_dir() {
                    value.canonicalize().unwrap_or(value)
                } else if let (Some(parent), Some(name)) = (
                    value.parent().and_then(|parent| parent.canonicalize().ok()),
                    value.file_name(),
                ) {
                    parent.join(name)
                } else {
                    value
                };
                path = Some(normalized);
            } else if let Some(value) = line.strip_prefix("branch refs/heads/") {
                branch = Some(value.to_string());
            } else if line == "prunable" || line.starts_with("prunable ") {
                prunable = true;
            }
        }
        Ok(registrations)
    }
}

impl TryFrom<&CheckoutInfo> for Vec<String> {
    type Error = GitError;

    fn try_from(checkout: &CheckoutInfo) -> Result<Self, Self::Error> {
        let (stdout, stderr, ok) = CommandText::try_from((
            checkout.root.as_path(),
            [
                "branch",
                "--sort=-committerdate",
                "--format=%(refname:short)",
            ]
            .as_slice(),
        ))?
        .0;
        if !ok {
            return Err(GitError::from((stdout.as_str(), stderr.as_str())));
        }
        Ok(stdout
            .lines()
            .map(|line| line.trim().to_string())
            .filter(|line| !line.is_empty())
            .collect())
    }
}

impl TryFrom<&CheckoutInfo> for Vec<BranchHolder> {
    type Error = GitError;

    fn try_from(checkout: &CheckoutInfo) -> Result<Self, Self::Error> {
        let registrations = Vec::<WorktreeRegistration>::try_from(checkout)?;
        let mut holders = Self::new();
        for branch in Vec::<String>::try_from(checkout)? {
            let mut path = None;
            for registration in &registrations {
                if !registration.prunable
                    && registration.path.is_dir()
                    && registration.branch.as_deref() == Some(branch.as_str())
                {
                    path = Some(registration.path.clone());
                    break;
                }
            }
            holders.push(BranchHolder {
                branch,
                checkout: path,
                change: BranchChange::default(),
            });
        }
        Ok(holders)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkedWorkspaceError {
    InvalidWorktreeDirectory(String),
    InvalidProjectDirectory(String),
    Git(String),
    DifferentRepository,
    NotLinkedWorktree,
    BranchMismatch { actual: String, expected: String },
}

impl fmt::Display for LinkedWorkspaceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidWorktreeDirectory(detail) => {
                write!(formatter, "invalid worktree directory: {detail}")
            }
            Self::InvalidProjectDirectory(detail) => {
                write!(formatter, "invalid project directory: {detail}")
            }
            Self::Git(detail) => formatter.write_str(detail),
            Self::DifferentRepository => {
                formatter.write_str("worktree belongs to a different repository")
            }
            Self::NotLinkedWorktree => {
                formatter.write_str("worktree directory is not a linked worktree")
            }
            Self::BranchMismatch { actual, expected } => {
                write!(
                    formatter,
                    "worktree is on branch {actual}, expected {expected}"
                )
            }
        }
    }
}

impl Error for LinkedWorkspaceError {}

pub struct ValidatedLinkedWorkspace {
    pub cwd: PathBuf,
    pub workspace_cwd: PathBuf,
    pub checkout: CheckoutInfo,
}

impl TryFrom<(&Path, &Path, &str)> for ValidatedLinkedWorkspace {
    type Error = LinkedWorkspaceError;

    fn try_from((cwd, workspace_cwd, branch): (&Path, &Path, &str)) -> Result<Self, Self::Error> {
        let cwd = cwd
            .canonicalize()
            .map_err(|error| LinkedWorkspaceError::InvalidWorktreeDirectory(error.to_string()))?;
        let workspace_cwd = workspace_cwd
            .canonicalize()
            .map_err(|error| LinkedWorkspaceError::InvalidProjectDirectory(error.to_string()))?;
        let checkout = CheckoutInfo::try_from(cwd.as_path())
            .map_err(|error| LinkedWorkspaceError::Git(error.0))?;
        let workspace = CheckoutInfo::try_from(workspace_cwd.as_path())
            .map_err(|error| LinkedWorkspaceError::Git(error.0))?;
        if checkout.common_dir != workspace.common_dir {
            return Err(LinkedWorkspaceError::DifferentRepository);
        }
        if !LinkedCheckout::from(cwd.as_path()).0 {
            return Err(LinkedWorkspaceError::NotLinkedWorktree);
        }
        let actual_branch =
            String::try_from(&checkout).map_err(|error| LinkedWorkspaceError::Git(error.0))?;
        if actual_branch != branch {
            return Err(LinkedWorkspaceError::BranchMismatch {
                actual: actual_branch,
                expected: branch.to_string(),
            });
        }
        Ok(Self {
            cwd,
            workspace_cwd,
            checkout,
        })
    }
}
