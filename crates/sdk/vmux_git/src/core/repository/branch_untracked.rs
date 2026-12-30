use std::collections::HashSet;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::core::command::{CommandOutput, GitCommand, SpoolAppend};
use crate::core::parse::DiffHeaderPath;
use crate::platform::{PlatformPathBytes, SeparatedDiffSpool};

use super::branch_diff::{BranchBase, BranchDiffContext};
use super::branch_highlight::BranchCheckout;
use super::branch_spool::BranchDiffCommandSpec;
use super::review_diff::DiffFileContent;
use super::{GitError, Repository};

pub(super) struct BranchPathsSpool;

pub(super) struct BranchPathsSpoolRequest<'a> {
    pub(super) root: &'a Path,
    pub(super) reference: &'a str,
    pub(super) merge_base: Option<&'a str>,
    pub(super) prefix: &'a Path,
    pub(super) paths: &'a [PathBuf],
    pub(super) output: &'a mut File,
}

impl TryFrom<BranchPathsSpoolRequest<'_>> for BranchPathsSpool {
    type Error = GitError;

    fn try_from(request: BranchPathsSpoolRequest<'_>) -> Result<Self, Self::Error> {
        let BranchPathsSpoolRequest {
            root,
            reference,
            merge_base,
            prefix,
            paths,
            output,
        } = request;
        let merge_base = match merge_base {
            Some(merge_base) => merge_base.to_string(),
            None => {
                if let Ok(checkout) = Repository::try_from((BranchCheckout(root), reference)) {
                    return Self::try_from(BranchPathsSpoolRequest {
                        root: &checkout.0,
                        reference,
                        merge_base: None,
                        prefix,
                        paths,
                        output,
                    });
                }
                BranchBase::try_from((root, reference))?.merge_base
            }
        };
        for value in [reference, merge_base.as_str()] {
            if value.is_empty()
                || value.starts_with('-')
                || value
                    .chars()
                    .any(|character| character.is_whitespace() || character.is_control())
            {
                return Err(GitError("invalid Git revision".to_string()));
            }
        }
        let branch = BranchDiffContext::from((root, reference, merge_base));
        let mut root_paths = Vec::new();
        let mut nested_paths = vec![Vec::new(); branch.submodules.len()];
        for path in paths {
            if !bool::from(BranchCheckout(path)) {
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
            SeparatedDiffSpool::try_from(&mut *output)?;
            let command = Command::from(BranchDiffCommandSpec {
                root,
                branch: &branch,
                context: 3,
                prefix,
                targets: &root_paths,
            });
            let _ = SpoolAppend::try_from((&command, &mut *output))?;
        }
        if branch.selected.is_none() && !root_paths.is_empty() {
            let untracked = UntrackedBranchPaths::try_from((root, root_paths.as_slice()))?.0;
            for path in &root_paths {
                if untracked.contains(&PlatformPathBytes::from(path.as_path()).0) {
                    UntrackedDiffSpool::try_from((root, &mut *output, prefix, path.as_path()))?;
                }
            }
        }
        for (index, (path, repository, reference)) in branch.submodules.iter().enumerate() {
            if nested_paths[index].is_empty() {
                continue;
            }
            Self::try_from(BranchPathsSpoolRequest {
                root: &repository.0,
                reference,
                merge_base: None,
                prefix: &prefix.join(path),
                paths: &nested_paths[index],
                output,
            })?;
        }
        Ok(Self)
    }
}

struct UntrackedBranchPaths(HashSet<Vec<u8>>);

impl TryFrom<(&Path, &[PathBuf])> for UntrackedBranchPaths {
    type Error = GitError;

    fn try_from((root, paths): (&Path, &[PathBuf])) -> Result<Self, Self::Error> {
        if paths.is_empty() {
            return Ok(Self(HashSet::new()));
        }
        let mut command = GitCommand::from(root).0;
        command
            .env("GIT_LITERAL_PATHSPECS", "1")
            .args(["ls-files", "--others", "--exclude-standard", "-z", "--"])
            .args(paths);
        let output = CommandOutput::try_from(&mut command)?.0;
        if !output.status.success() {
            return Err(GitError::from(&output));
        }
        Ok(Self(
            output
                .stdout
                .split(|byte| *byte == 0)
                .filter(|path| !path.is_empty())
                .map(<[u8]>::to_vec)
                .collect(),
        ))
    }
}

struct UntrackedDiffSpool;

impl TryFrom<(&Path, &mut File, &Path, &Path)> for UntrackedDiffSpool {
    type Error = GitError;

    fn try_from(
        (root, output, prefix, path): (&Path, &mut File, &Path, &Path),
    ) -> Result<Self, Self::Error> {
        SeparatedDiffSpool::try_from(&mut *output)?;
        let content = DiffFileContent::try_from((BranchCheckout(root), path))?;
        let display = prefix.join(path).to_string_lossy().into_owned();
        let left = DiffHeaderPath::from(("a/", display.as_str())).0;
        let right = DiffHeaderPath::from(("b/", display.as_str())).0;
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
        Ok(Self)
    }
}
