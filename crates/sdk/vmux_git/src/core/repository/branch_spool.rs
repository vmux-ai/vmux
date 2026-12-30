use std::path::{Path, PathBuf};
use std::process::Command;

use crate::core::command::{CommandOutput, GitCommand};

use super::GitError;
use super::branch_diff::{BranchDiff, BranchDiffContext};

pub(super) struct BranchDiffCommandSpec<'a> {
    pub(super) root: &'a Path,
    pub(super) branch: &'a BranchDiffContext,
    pub(super) context: u32,
    pub(super) prefix: &'a Path,
    pub(super) targets: &'a [PathBuf],
}

impl From<BranchDiffCommandSpec<'_>> for Command {
    fn from(spec: BranchDiffCommandSpec<'_>) -> Self {
        let unified = format!("--unified={}", spec.context);
        let mut command = GitCommand::from(spec.root).0;
        command
            .arg("diff")
            .arg("--no-ext-diff")
            .arg("--no-textconv")
            .arg("--find-renames")
            .arg("--find-copies")
            .arg("--submodule=diff")
            .arg(&unified);
        if !spec.prefix.as_os_str().is_empty() {
            let prefix = spec.prefix.to_string_lossy();
            command
                .arg(format!("--src-prefix=a/{prefix}/"))
                .arg(format!("--dst-prefix=b/{prefix}/"));
        }
        command.arg(&spec.branch.merge_base);
        if let Some(selected) = &spec.branch.selected {
            command.arg(selected);
        }
        if !spec.targets.is_empty() {
            command.env("GIT_LITERAL_PATHSPECS", "1").arg("--");
            for target in spec.targets {
                command.arg(target);
            }
        } else if !spec.branch.submodules.is_empty() {
            command.arg("--").arg(".");
            for (path, _, _) in &spec.branch.submodules {
                command.arg(format!(":(exclude,literal){}", path.to_string_lossy()));
            }
        } else {
            command.arg("--");
        }
        command
    }
}

pub(super) struct BranchDiffText(pub(super) String);

impl TryFrom<BranchDiffCommandSpec<'_>> for BranchDiffText {
    type Error = GitError;

    fn try_from(spec: BranchDiffCommandSpec<'_>) -> Result<Self, Self::Error> {
        let branch = spec.branch;
        let context = spec.context;
        let prefix = spec.prefix;
        let targets = spec.targets;
        let mut command = Command::from(spec);
        let output = CommandOutput::try_from(&mut command)?.0;
        if !output.status.success() {
            return Err(GitError::from(&output));
        }
        let mut stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        if !targets.is_empty() {
            return Ok(Self(stdout));
        }
        for (path, repository, reference) in &branch.submodules {
            let nested_prefix = prefix.join(path);
            let nested = Self::try_from((
                BranchDiff(&repository.0),
                reference.as_str(),
                context,
                nested_prefix.as_path(),
            ))?
            .0;
            if nested.trim().is_empty() {
                continue;
            }
            if !stdout.is_empty() && !stdout.ends_with('\n') {
                stdout.push('\n');
            }
            stdout.push_str(&nested);
        }
        Ok(Self(stdout))
    }
}
