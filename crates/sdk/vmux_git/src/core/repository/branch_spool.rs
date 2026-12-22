use std::io::{Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use crate::core::command::GitCommand;

use super::branch_diff::{BranchDiffContext, BranchDiffOps};
use super::branch_paths::BranchPathsOps;
use super::review_diff::{DiffSource, ReviewDiffDocument};
use super::{GitError, GitRepository};

pub(super) trait BranchSpoolOps {
    fn branch_diff_text_with(
        &self,
        branch: &BranchDiffContext,
        context: u32,
        prefix: &Path,
        targets: &[PathBuf],
    ) -> Result<String, GitError>;

    fn branch_diff_command(
        &self,
        branch: &BranchDiffContext,
        context: u32,
        prefix: &Path,
        targets: &[PathBuf],
    ) -> Command;

    fn branch_diff_source_for_paths_at(
        &self,
        reference: &str,
        prefix: &Path,
        paths: &[PathBuf],
    ) -> Result<DiffSource, GitError>;
}

impl BranchSpoolOps for GitRepository {
    fn branch_diff_text_with(
        &self,
        branch: &BranchDiffContext,
        context: u32,
        prefix: &Path,
        targets: &[PathBuf],
    ) -> Result<String, GitError> {
        let mut command = self.branch_diff_command(branch, context, prefix, targets);
        let output = GitCommand::output(&mut command)?;
        if !output.status.success() {
            return Err(GitCommand::error(
                &String::from_utf8_lossy(&output.stdout),
                &String::from_utf8_lossy(&output.stderr),
            ));
        }
        let mut stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        if !targets.is_empty() {
            return Ok(stdout);
        }
        for (path, repository, reference) in &branch.submodules {
            let nested_prefix = prefix.join(path);
            let nested = repository.branch_diff_text(reference, context, &nested_prefix)?;
            if nested.trim().is_empty() {
                continue;
            }
            if !stdout.is_empty() && !stdout.ends_with('\n') {
                stdout.push('\n');
            }
            stdout.push_str(&nested);
        }
        Ok(stdout)
    }

    fn branch_diff_command(
        &self,
        branch: &BranchDiffContext,
        context: u32,
        prefix: &Path,
        targets: &[PathBuf],
    ) -> Command {
        let unified = format!("--unified={context}");
        let mut command = GitCommand::command(&self.0);
        command
            .arg("diff")
            .arg("--no-ext-diff")
            .arg("--no-textconv")
            .arg("--find-renames")
            .arg("--find-copies")
            .arg("--submodule=diff")
            .arg(&unified);
        if !prefix.as_os_str().is_empty() {
            let prefix = prefix.to_string_lossy();
            command
                .arg(format!("--src-prefix=a/{prefix}/"))
                .arg(format!("--dst-prefix=b/{prefix}/"));
        }
        command.arg(&branch.merge_base);
        if let Some(selected) = &branch.selected {
            command.arg(selected);
        }
        if !targets.is_empty() {
            command.env("GIT_LITERAL_PATHSPECS", "1").arg("--");
            for target in targets {
                command.arg(target);
            }
        } else if !branch.submodules.is_empty() {
            command.arg("--").arg(".");
            for (path, _, _) in &branch.submodules {
                command.arg(format!(":(exclude,literal){}", path.to_string_lossy()));
            }
        } else {
            command.arg("--");
        }
        command
    }

    fn branch_diff_source_for_paths_at(
        &self,
        reference: &str,
        prefix: &Path,
        paths: &[PathBuf],
    ) -> Result<DiffSource, GitError> {
        let mut file = tempfile::NamedTempFile::new()
            .map_err(|error| GitError(format!("failed to create diff spool: {error}")))?;
        self.branch_diff_spool_for_paths_at(reference, prefix, paths, file.as_file_mut())?;
        file.as_file_mut()
            .seek(SeekFrom::Start(0))
            .map_err(|error| GitError(format!("failed to rewind diff spool: {error}")))?;
        Ok(DiffSource::Review(Arc::new(ReviewDiffDocument::read(
            file, true,
        )?)))
    }
}
