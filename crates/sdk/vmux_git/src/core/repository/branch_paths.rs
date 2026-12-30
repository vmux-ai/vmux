use std::io::{Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;

use crate::platform::PlatformPath;

use super::GitError;
use super::branch_untracked::{BranchPathsSpool, BranchPathsSpoolRequest};
use super::review_diff::{DiffSource, ReviewDiffDocument};

impl TryFrom<(&Path, &str, Option<&str>, &[Vec<u8>])> for DiffSource {
    type Error = GitError;

    fn try_from(
        (root, reference, merge_base, paths): (&Path, &str, Option<&str>, &[Vec<u8>]),
    ) -> Result<Self, Self::Error> {
        let paths = paths
            .iter()
            .map(|path| PlatformPath::from(path.as_slice()).0)
            .collect::<Vec<_>>();
        let mut file = tempfile::NamedTempFile::new()
            .map_err(|error| GitError(format!("failed to create diff spool: {error}")))?;
        BranchPathsSpool::try_from(BranchPathsSpoolRequest {
            root,
            reference,
            merge_base,
            prefix: Path::new(""),
            paths: &paths,
            output: file.as_file_mut(),
        })?;
        file.as_file_mut()
            .seek(SeekFrom::Start(0))
            .map_err(|error| GitError(format!("failed to rewind diff spool: {error}")))?;
        Ok(Self::Review(Arc::new(ReviewDiffDocument::try_from((
            file, true,
        ))?)))
    }
}
