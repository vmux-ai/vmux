use std::path::Path;
use std::sync::Arc;

use crate::core::command::GitCommand;
use crate::event::{BranchFileEntry, PathChange};

use super::branch_diff::BranchBase;
use super::branch_highlight::BranchCheckout;
use super::catalog::{BranchFilesCatalog, BranchFilesCatalogData};
use super::{BranchIsCurrent, GitBranchFileEntries, GitError, Repository};

#[derive(Clone, Copy)]
pub(crate) struct BranchFiles<'a>(pub(crate) &'a Path);

impl BranchFiles<'_> {
    pub(crate) fn catalog(self, reference: &str) -> Result<BranchFilesCatalog, GitError> {
        let repository = BranchCheckout(self.0)
            .worktree_for(reference)
            .unwrap_or_else(|| Repository::at(self.0));
        let base = BranchBase::try_from((repository.0.as_path(), reference))?;
        let mut files = BranchFileEntries::try_from((
            repository.0.as_path(),
            reference,
            Path::new(""),
            base.merge_base.as_str(),
        ))?
        .0;
        files.sort_by(|left, right| left.path_bytes.cmp(&right.path_bytes));
        files.dedup_by(|left, right| left.path_bytes == right.path_bytes);
        Ok(BranchFilesCatalog(Arc::new(BranchFilesCatalogData {
            files,
            #[cfg(feature = "ui")]
            source: repository.0,
            #[cfg(feature = "ui")]
            base_ref: base.reference,
            #[cfg(feature = "ui")]
            merge_base: base.merge_base,
        })))
    }
}

struct BranchFileEntries(Vec<BranchFileEntry>);

impl TryFrom<(&Path, &str, &Path, &str)> for BranchFileEntries {
    type Error = GitError;

    fn try_from(
        (root, reference, prefix, merge_base): (&Path, &str, &Path, &str),
    ) -> Result<Self, Self::Error> {
        let current = BranchIsCurrent::from((root, reference)).0;
        let submodules = if current {
            BranchCheckout(root).submodules()
        } else {
            Vec::new()
        };
        let mut command = GitCommand::command(root);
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
        let mut files = GitBranchFileEntries::from((prefix, output.stdout.as_slice())).0;
        if current {
            let (untracked, stderr, ok) = GitCommand::read_bytes(
                root,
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
                files.push(BranchFileEntry::from((
                    prefix,
                    path,
                    None,
                    PathChange::Added,
                )));
            }
            for (path, repository, branch) in submodules {
                let checkout = BranchCheckout(&repository.0)
                    .worktree_for(&branch)
                    .unwrap_or(repository);
                let base = BranchBase::try_from((checkout.0.as_path(), branch.as_str()))?;
                let nested = Self::try_from((
                    checkout.0.as_path(),
                    branch.as_str(),
                    prefix.join(path).as_path(),
                    base.merge_base.as_str(),
                ))?;
                files.extend(nested.0);
            }
        }
        Ok(Self(files))
    }
}
