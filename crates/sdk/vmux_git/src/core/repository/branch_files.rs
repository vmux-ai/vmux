use std::path::Path;
use std::sync::Arc;

use crate::core::command::GitCommand;
use crate::event::{GitBranchFileEntry, GitPathChange};

use super::branch_diff::BranchDiffOps;
use super::branch_highlight::BranchHighlightOps;
use super::catalog::{BranchFilesCatalog, BranchFilesCatalogData};
use super::{GitBranchFileEntries, GitError, GitRepository, GitRepositoryCmd, RepositoryExt};

pub(crate) trait BranchFilesOps {
    fn branch_files_catalog(&self, reference: &str) -> Result<BranchFilesCatalog, GitError>;

    fn branch_files_against(
        &self,
        reference: &str,
        prefix: &Path,
        merge_base: &str,
    ) -> Result<Vec<GitBranchFileEntry>, GitError>;
}

impl BranchFilesOps for GitRepository {
    fn branch_files_catalog(&self, reference: &str) -> Result<BranchFilesCatalog, GitError> {
        let repository = self
            .branch_checkout(reference)
            .unwrap_or_else(|| self.clone());
        let base = repository.branch_base(reference)?;
        let mut files =
            repository.branch_files_against(reference, Path::new(""), &base.merge_base)?;
        files.sort_by(|left, right| left.path_bytes.cmp(&right.path_bytes));
        files.dedup_by(|left, right| left.path_bytes == right.path_bytes);
        Ok(BranchFilesCatalog(Arc::new(BranchFilesCatalogData {
            files,
            source: repository.path().to_path_buf(),
            base_ref: base.reference,
            merge_base: base.merge_base,
        })))
    }

    fn branch_files_against(
        &self,
        reference: &str,
        prefix: &Path,
        merge_base: &str,
    ) -> Result<Vec<GitBranchFileEntry>, GitError> {
        let current = GitRepositoryCmd(&self.0).branch_is_current(reference);
        let submodules = if current {
            self.branch_submodules()
        } else {
            Vec::new()
        };
        let mut command = GitCommand::command(&self.0);
        command
            .env("GIT_OPTIONAL_LOCKS", "0")
            .arg("diff")
            .arg("--name-status")
            .arg("-z")
            .arg("--find-renames")
            .arg("--find-copies")
            .arg(merge_base);
        if !current {
            command.arg(reference);
        }
        command.arg("--");
        if !submodules.is_empty() {
            command.arg(".");
            for (path, _, _) in &submodules {
                command.arg(format!(":(exclude,literal){}", path.to_string_lossy()));
            }
        }
        let output = GitCommand::output(&mut command)?;
        if !output.status.success() {
            return Err(GitCommand::error(
                &String::from_utf8_lossy(&output.stdout),
                &String::from_utf8_lossy(&output.stderr),
            ));
        }
        let mut files = GitBranchFileEntries::parse(&output.stdout, prefix);
        if current {
            let (untracked, stderr, ok) = GitCommand::read_bytes(
                &self.0,
                &["ls-files", "--others", "--exclude-standard", "-z"],
            )?;
            if !ok {
                return Err(GitCommand::error(
                    &String::from_utf8_lossy(&untracked),
                    &stderr,
                ));
            }
            for path in untracked
                .split(|byte| *byte == 0)
                .filter(|path| !path.is_empty())
            {
                files.push(GitBranchFileEntries::entry(
                    prefix,
                    path,
                    None,
                    GitPathChange::Added,
                ));
            }
            for (path, repository, branch) in submodules {
                files.extend(repository.branch_files(&branch, &prefix.join(path))?);
            }
        }
        Ok(files)
    }
}
