use std::path::Path;
use std::sync::Arc;

use crate::core::command::{CommandOutput, GitCommand};
use crate::event::{BranchFileEntry, PathChange};

use super::branch_diff::BranchBase;
use super::branch_highlight::BranchCheckout;
use super::catalog::{BranchFilesCatalog, BranchFilesCatalogData};
use super::{BranchIsCurrent, GitBranchFileEntries, GitError, Repository};

impl TryFrom<(&Path, &str)> for BranchFilesCatalog {
    type Error = GitError;

    fn try_from((root, reference): (&Path, &str)) -> Result<Self, Self::Error> {
        let repository = Repository::try_from((BranchCheckout(root), reference))
            .unwrap_or_else(|()| Repository(root.to_path_buf()));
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
        Ok(Self(Arc::new(BranchFilesCatalogData {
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
            Vec::from(BranchCheckout(root))
        } else {
            Vec::new()
        };
        let mut command = GitCommand::from(root).0;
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
        let output = CommandOutput::try_from(&mut command)?.0;
        if !output.status.success() {
            return Err(GitError::from(&output));
        }
        let mut files = GitBranchFileEntries::from((prefix, output.stdout.as_slice())).0;
        if current {
            let untracked = CommandOutput::try_from((
                root,
                ["ls-files", "--others", "--exclude-standard", "-z"].as_slice(),
            ))?
            .0;
            if !untracked.status.success() {
                return Err(GitError::from(&untracked));
            }
            for path in untracked
                .stdout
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
                let checkout =
                    Repository::try_from((BranchCheckout(&repository.0), branch.as_str()))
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
