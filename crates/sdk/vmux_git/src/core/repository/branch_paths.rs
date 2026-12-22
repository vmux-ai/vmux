use std::collections::HashSet;
use std::fs::File;
use std::io::{Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::core::command::GitCommand;
use crate::platform::{GitPlatform, Host};

use super::branch_diff::BranchDiffOps;
use super::branch_highlight::BranchHighlightOps;
use super::branch_spool::BranchSpoolOps;
use super::branch_untracked::BranchUntrackedOps;
use super::review_diff::{DiffSource, ReviewDiffDocument};
use super::{GitError, GitRepository};

pub(crate) trait BranchPathsOps {
    fn branch_diff_source_for_paths(
        &self,
        reference: &str,
        paths: &[Vec<u8>],
    ) -> Result<DiffSource, GitError>;

    fn branch_diff_source_for_paths_against(
        &self,
        reference: &str,
        merge_base: &str,
        paths: &[Vec<u8>],
    ) -> Result<DiffSource, GitError>;

    fn branch_diff_spool_for_paths_at(
        &self,
        reference: &str,
        prefix: &Path,
        paths: &[PathBuf],
        output: &mut File,
    ) -> Result<(), GitError>;

    fn separate_diff_spool(output: &mut File) -> Result<(), GitError>;

    fn untracked_paths(&self, paths: &[PathBuf]) -> Result<HashSet<Vec<u8>>, GitError>;
}

impl BranchPathsOps for GitRepository {
    fn branch_diff_source_for_paths(
        &self,
        reference: &str,
        paths: &[Vec<u8>],
    ) -> Result<DiffSource, GitError> {
        let paths = paths
            .iter()
            .map(|path| GitCommand::path_from_bytes(path))
            .collect::<Vec<_>>();
        self.branch_diff_source_for_paths_at(reference, Path::new(""), &paths)
    }

    fn branch_diff_source_for_paths_against(
        &self,
        reference: &str,
        merge_base: &str,
        paths: &[Vec<u8>],
    ) -> Result<DiffSource, GitError> {
        let paths = paths
            .iter()
            .map(|path| GitCommand::path_from_bytes(path))
            .collect::<Vec<_>>();
        let mut file = tempfile::NamedTempFile::new()
            .map_err(|error| GitError(format!("failed to create diff spool: {error}")))?;
        self.branch_diff_spool_for_paths_at_against(
            reference,
            merge_base,
            Path::new(""),
            &paths,
            file.as_file_mut(),
        )?;
        file.as_file_mut()
            .seek(SeekFrom::Start(0))
            .map_err(|error| GitError(format!("failed to rewind diff spool: {error}")))?;
        Ok(DiffSource::Review(Arc::new(ReviewDiffDocument::read(
            file, true,
        )?)))
    }

    fn branch_diff_spool_for_paths_at(
        &self,
        reference: &str,
        prefix: &Path,
        paths: &[PathBuf],
        output: &mut File,
    ) -> Result<(), GitError> {
        if let Some(checkout) = self.branch_checkout(reference) {
            return checkout.branch_diff_spool_for_paths_at(reference, prefix, paths, output);
        }
        let base = self.branch_base(reference)?;
        self.branch_diff_spool_for_paths_at_against(
            reference,
            &base.merge_base,
            prefix,
            paths,
            output,
        )
    }

    fn separate_diff_spool(output: &mut File) -> Result<(), GitError> {
        Host::separate_diff_spool(output)
    }

    fn untracked_paths(&self, paths: &[PathBuf]) -> Result<HashSet<Vec<u8>>, GitError> {
        if paths.is_empty() {
            return Ok(HashSet::new());
        }
        let mut command = GitCommand::command(&self.0);
        command
            .env("GIT_LITERAL_PATHSPECS", "1")
            .args(["ls-files", "--others", "--exclude-standard", "-z", "--"])
            .args(paths);
        let output = GitCommand::output(&mut command)?;
        if !output.status.success() {
            return Err(GitCommand::error(
                &String::from_utf8_lossy(&output.stdout),
                &String::from_utf8_lossy(&output.stderr),
            ));
        }
        Ok(output
            .stdout
            .split(|byte| *byte == 0)
            .filter(|path| !path.is_empty())
            .map(<[u8]>::to_vec)
            .collect())
    }
}
