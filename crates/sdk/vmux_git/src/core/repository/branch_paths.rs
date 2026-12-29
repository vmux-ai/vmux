use std::io::{Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;

use crate::core::command::GitCommand;

use super::GitError;
use super::branch_untracked::{BranchPathsSpool, BranchPathsSpoolRequest};
use super::review_diff::{DiffSource, ReviewDiffDocument};

#[derive(Clone, Copy)]
pub(crate) struct BranchPaths<'a>(pub(crate) &'a Path);

impl BranchPaths<'_> {
    pub(crate) fn diff_source(
        self,
        reference: &str,
        paths: &[Vec<u8>],
    ) -> Result<DiffSource, GitError> {
        let paths = paths
            .iter()
            .map(|path| GitCommand::path_from_bytes(path))
            .collect::<Vec<_>>();
        let mut file = tempfile::NamedTempFile::new()
            .map_err(|error| GitError(format!("failed to create diff spool: {error}")))?;
        BranchPathsSpool::try_from(BranchPathsSpoolRequest {
            root: self.0,
            reference,
            merge_base: None,
            prefix: Path::new(""),
            paths: &paths,
            output: file.as_file_mut(),
        })?;
        file.as_file_mut()
            .seek(SeekFrom::Start(0))
            .map_err(|error| GitError(format!("failed to rewind diff spool: {error}")))?;
        Ok(DiffSource::Review(Arc::new(ReviewDiffDocument::read(
            file, true,
        )?)))
    }

    #[cfg(feature = "ui")]
    pub(crate) fn diff_source_against(
        self,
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
        BranchPathsSpool::try_from(BranchPathsSpoolRequest {
            root: self.0,
            reference,
            merge_base: Some(merge_base),
            prefix: Path::new(""),
            paths: &paths,
            output: file.as_file_mut(),
        })?;
        file.as_file_mut()
            .seek(SeekFrom::Start(0))
            .map_err(|error| GitError(format!("failed to rewind diff spool: {error}")))?;
        Ok(DiffSource::Review(Arc::new(ReviewDiffDocument::read(
            file, true,
        )?)))
    }
}
