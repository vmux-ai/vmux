#[cfg(any(feature = "ui", test))]
use std::collections::HashSet;
use std::fs::File;
#[cfg(feature = "ui")]
use std::io::{Seek, SeekFrom};
#[cfg(not(any(feature = "ui", test)))]
use std::marker::PhantomData;
use std::path::Path;
#[cfg(any(feature = "ui", test))]
use std::path::PathBuf;
#[cfg(feature = "ui")]
use std::sync::Arc;

#[cfg(any(feature = "ui", test))]
use crate::core::command::GitCommand;
use crate::platform::SeparatedDiffSpool;

use super::GitError;
#[cfg(any(feature = "ui", test))]
use super::branch_diff::BranchDiff;
#[cfg(any(feature = "ui", test))]
use super::branch_highlight::BranchCheckout;
#[cfg(any(feature = "ui", test))]
use super::branch_spool::BranchSpool;
#[cfg(any(feature = "ui", test))]
use super::branch_untracked::BranchUntracked;
#[cfg(any(feature = "ui", test))]
use super::review_diff::DiffSource;
#[cfg(feature = "ui")]
use super::review_diff::ReviewDiffDocument;

#[derive(Clone, Copy)]
pub(crate) struct BranchPaths<'a>(
    #[cfg(any(feature = "ui", test))] pub(crate) &'a Path,
    #[cfg(not(any(feature = "ui", test)))] PhantomData<&'a Path>,
);

impl BranchPaths<'_> {
    #[cfg(any(feature = "ui", test))]
    pub(crate) fn diff_source(
        self,
        reference: &str,
        paths: &[Vec<u8>],
    ) -> Result<DiffSource, GitError> {
        let paths = paths
            .iter()
            .map(|path| GitCommand::path_from_bytes(path))
            .collect::<Vec<_>>();
        BranchSpool(self.0).diff_source_at(reference, Path::new(""), &paths)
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
        BranchUntracked(self.0).spool_paths_against(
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

    #[cfg(any(feature = "ui", test))]
    pub(super) fn spool_at(
        self,
        reference: &str,
        prefix: &Path,
        paths: &[PathBuf],
        output: &mut File,
    ) -> Result<(), GitError> {
        if let Some(checkout) = BranchCheckout(self.0).worktree_for(reference) {
            return BranchPaths(&checkout.0).spool_at(reference, prefix, paths, output);
        }
        let base = BranchDiff(self.0).base(reference)?;
        BranchUntracked(self.0).spool_paths_against(
            reference,
            &base.merge_base,
            prefix,
            paths,
            output,
        )
    }

    pub(super) fn separate_spool(output: &mut File) -> Result<(), GitError> {
        SeparatedDiffSpool::try_from(output)?;
        Ok(())
    }

    #[cfg(any(feature = "ui", test))]
    pub(super) fn untracked(self, paths: &[PathBuf]) -> Result<HashSet<Vec<u8>>, GitError> {
        if paths.is_empty() {
            return Ok(HashSet::new());
        }
        let mut command = GitCommand::command(self.0);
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
