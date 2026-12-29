use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::core::command::GitCommand;
use crate::core::parse::DiffHeaderPath;

use super::branch_diff::BranchDiff;
use super::branch_highlight::BranchCheckout;
use super::branch_paths::BranchPaths;
use super::branch_spool::BranchSpool;
use super::{GitError, GitRepositoryCmd};

#[derive(Clone, Copy)]
pub(super) struct BranchUntracked<'a>(pub(super) &'a Path);

impl BranchUntracked<'_> {
    pub(super) fn spool_paths_against(
        self,
        reference: &str,
        merge_base: &str,
        prefix: &Path,
        paths: &[PathBuf],
        output: &mut File,
    ) -> Result<(), GitError> {
        let reference = GitRepositoryCmd(self.0).revision(reference)?;
        let merge_base = GitRepositoryCmd(self.0).revision(merge_base)?;
        let branch = BranchDiff(self.0).context_against(reference, merge_base.to_string());
        let mut root_paths = Vec::new();
        let mut nested_paths = vec![Vec::new(); branch.submodules.len()];
        for path in paths {
            if !BranchCheckout::safe_relative_path(path) {
                return Err(GitError("invalid branch diff path".to_string()));
            }
            let mut nested = false;
            for (index, (submodule, _, _)) in branch.submodules.iter().enumerate() {
                let Ok(path) = path.strip_prefix(submodule) else {
                    continue;
                };
                if path.as_os_str().is_empty() {
                    continue;
                }
                nested_paths[index].push(path.to_path_buf());
                nested = true;
                break;
            }
            if !nested {
                root_paths.push(path.clone());
            }
        }
        if !root_paths.is_empty() {
            BranchPaths::separate_spool(output)?;
            let mut command = BranchSpool(self.0).diff_command(&branch, 3, prefix, &root_paths);
            GitCommand::spool_into(&mut command, output)?;
        }
        if branch.selected.is_none() && !root_paths.is_empty() {
            let untracked = BranchPaths(self.0).untracked(&root_paths)?;
            for path in &root_paths {
                if untracked.contains(&GitCommand::path_bytes(path)) {
                    self.append_diff(output, prefix, path)?;
                }
            }
        }
        for (index, (path, repository, reference)) in branch.submodules.iter().enumerate() {
            if nested_paths[index].is_empty() {
                continue;
            }
            BranchPaths(&repository.0).spool_at(
                reference,
                &prefix.join(path),
                &nested_paths[index],
                output,
            )?;
        }
        Ok(())
    }

    pub(super) fn append_diff(
        self,
        output: &mut File,
        prefix: &Path,
        path: &Path,
    ) -> Result<(), GitError> {
        BranchPaths::separate_spool(output)?;
        let content = BranchCheckout(self.0).read_diff_file(path)?;
        let display = prefix.join(path).to_string_lossy().into_owned();
        let left = DiffHeaderPath::format_segment("a/", &display);
        let right = DiffHeaderPath::format_segment("b/", &display);
        writeln!(output, "diff --git {left} {right}")
            .and_then(|_| writeln!(output, "--- /dev/null"))
            .and_then(|_| writeln!(output, "+++ {right}"))
            .and_then(|_| writeln!(output, "@@ -0,0 +1 @@"))
            .map_err(|error| GitError(format!("failed to append diff spool: {error}")))?;
        if let Some(content) = content.text {
            for line in content.lines() {
                writeln!(output, "+{line}")
                    .map_err(|error| GitError(format!("failed to append diff spool: {error}")))?;
            }
        } else {
            let megabytes = content.too_large_bytes as f64 / (1024.0 * 1024.0);
            writeln!(
                output,
                "+Preview unavailable for this {megabytes:.1} MB file"
            )
            .map_err(|error| GitError(format!("failed to append diff spool: {error}")))?;
        }
        Ok(())
    }
}
