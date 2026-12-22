use std::io::Write;
use std::path::{Path, PathBuf};

use crate::core::command::GitCommand;

use super::branch_diff::BranchDiffOps;
use super::branch_highlight::BranchHighlightOps;
use super::branch_paths::BranchPathsOps;
use super::branch_spool::BranchSpoolOps;
use super::{GitError, GitRepository, GitRepositoryCmd};

pub(super) trait BranchUntrackedOps {
    fn branch_diff_spool_for_paths_at_against(
        &self,
        reference: &str,
        merge_base: &str,
        prefix: &Path,
        paths: &[PathBuf],
        output: &mut std::fs::File,
    ) -> Result<(), GitError>;

    fn append_untracked_diff(
        &self,
        output: &mut std::fs::File,
        prefix: &Path,
        path: &Path,
    ) -> Result<(), GitError>;
}

impl BranchUntrackedOps for GitRepository {
    fn branch_diff_spool_for_paths_at_against(
        &self,
        reference: &str,
        merge_base: &str,
        prefix: &Path,
        paths: &[PathBuf],
        output: &mut std::fs::File,
    ) -> Result<(), GitError> {
        let reference = GitRepositoryCmd(&self.0).revision(reference)?;
        let merge_base = GitRepositoryCmd(&self.0).revision(merge_base)?;
        let branch = self.branch_diff_context_against(reference, merge_base.to_string());
        let mut root_paths = Vec::new();
        let mut nested_paths = vec![Vec::new(); branch.submodules.len()];
        for path in paths {
            if !Self::safe_relative_path(path) {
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
            Self::separate_diff_spool(output)?;
            let mut command = self.branch_diff_command(&branch, 3, prefix, &root_paths);
            GitCommand::spool_into(&mut command, output)?;
        }
        if branch.selected.is_none() && !root_paths.is_empty() {
            let untracked = self.untracked_paths(&root_paths)?;
            for path in &root_paths {
                if untracked.contains(&GitCommand::path_bytes(path)) {
                    self.append_untracked_diff(output, prefix, path)?;
                }
            }
        }
        for (index, (path, repository, reference)) in branch.submodules.iter().enumerate() {
            if nested_paths[index].is_empty() {
                continue;
            }
            repository.branch_diff_spool_for_paths_at(
                reference,
                &prefix.join(path),
                &nested_paths[index],
                output,
            )?;
        }
        Ok(())
    }

    fn append_untracked_diff(
        &self,
        output: &mut std::fs::File,
        prefix: &Path,
        path: &Path,
    ) -> Result<(), GitError> {
        Self::separate_diff_spool(output)?;
        let content = self.read_diff_file(path)?;
        let display = prefix.join(path).to_string_lossy().into_owned();
        let left = crate::core::parse::DiffHeaderPath::format_segment("a/", &display);
        let right = crate::core::parse::DiffHeaderPath::format_segment("b/", &display);
        writeln!(output, "diff --git {left} {right}")
            .and_then(|_| writeln!(output, "--- /dev/null"))
            .and_then(|_| writeln!(output, "+++ {right}"))
            .and_then(|_| writeln!(output, "@@ -0,0 +1 @@"))
            .map_err(|error| GitError(format!("failed to append diff spool: {error}")))?;
        if let Some(content) = content.text {
            for (index, line) in content.lines().enumerate() {
                if index % 256 == 0 && vmux_job::blocking::BlockingCancellation::canceled() {
                    return Err(GitError("git command canceled".to_string()));
                }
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
