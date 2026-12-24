#[cfg(any(feature = "ui", test))]
use std::io::{Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Command;
#[cfg(any(feature = "ui", test))]
use std::sync::Arc;

use crate::core::command::GitCommand;

use super::GitError;
use super::branch_diff::{BranchDiff, BranchDiffContext};
#[cfg(any(feature = "ui", test))]
use super::branch_paths::BranchPaths;
#[cfg(any(feature = "ui", test))]
use super::review_diff::{DiffSource, ReviewDiffDocument};

#[derive(Clone, Copy)]
pub(super) struct BranchSpool<'a>(pub(super) &'a Path);

impl BranchSpool<'_> {
    pub(super) fn diff_text_with(
        self,
        branch: &BranchDiffContext,
        context: u32,
        prefix: &Path,
        targets: &[PathBuf],
    ) -> Result<String, GitError> {
        let mut command = self.diff_command(branch, context, prefix, targets);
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
            let nested = BranchDiff(&repository.0).text(reference, context, &nested_prefix)?;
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

    pub(super) fn diff_command(
        self,
        branch: &BranchDiffContext,
        context: u32,
        prefix: &Path,
        targets: &[PathBuf],
    ) -> Command {
        let unified = format!("--unified={context}");
        let mut command = GitCommand::command(self.0);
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

    #[cfg(any(feature = "ui", test))]
    pub(super) fn diff_source_at(
        self,
        reference: &str,
        prefix: &Path,
        paths: &[PathBuf],
    ) -> Result<DiffSource, GitError> {
        let mut file = tempfile::NamedTempFile::new()
            .map_err(|error| GitError(format!("failed to create diff spool: {error}")))?;
        BranchPaths(self.0).spool_at(reference, prefix, paths, file.as_file_mut())?;
        file.as_file_mut()
            .seek(SeekFrom::Start(0))
            .map_err(|error| GitError(format!("failed to rewind diff spool: {error}")))?;
        Ok(DiffSource::Review(Arc::new(ReviewDiffDocument::read(
            file, true,
        )?)))
    }
}
