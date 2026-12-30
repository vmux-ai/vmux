use std::collections::HashSet;
use std::path::Path;
use std::process::Command;

use tempfile::NamedTempFile;

use crate::core::command::{CommandOutput, GitCommand, SpooledDiff};

use super::GitError;
use super::review_diff::SpoolHunkRanges;

struct DiffCommand(Command);

impl From<(&Path, &Path, bool, u32)> for DiffCommand {
    fn from((root, target, cached, context): (&Path, &Path, bool, u32)) -> Self {
        let unified = format!("--unified={context}");
        let mut command = GitCommand::from(root).0;
        command
            .env("GIT_LITERAL_PATHSPECS", "1")
            .arg("diff")
            .arg("--no-ext-diff")
            .arg("--no-textconv");
        if cached {
            command.arg("--cached");
        }
        command.arg(&unified).arg("--").arg(target);
        Self(command)
    }
}

pub(super) struct DiffText(pub(super) String);

impl TryFrom<(&Path, &Path, bool, u32)> for DiffText {
    type Error = GitError;

    fn try_from(args: (&Path, &Path, bool, u32)) -> Result<Self, Self::Error> {
        let mut command = DiffCommand::from(args).0;
        let output = CommandOutput::try_from(&mut command)?.0;
        if output.status.success() {
            return Ok(Self(String::from_utf8_lossy(&output.stdout).into_owned()));
        }
        Err(GitError(
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        ))
    }
}

pub(super) struct DiffSpoolFile(pub(super) NamedTempFile);

impl TryFrom<(&Path, &Path, bool, u32)> for DiffSpoolFile {
    type Error = GitError;

    fn try_from(args: (&Path, &Path, bool, u32)) -> Result<Self, Self::Error> {
        let command = DiffCommand::from(args).0;
        Ok(Self(SpooledDiff::try_from(&command)?.0))
    }
}

pub(super) struct StagedDiffLines(pub(super) HashSet<u32>);

impl From<(&Path, &Path)> for StagedDiffLines {
    fn from((root, target): (&Path, &Path)) -> Self {
        let Ok(ranges) = DiffSpoolFile::try_from((root, target, true, 0))
            .and_then(|file| SpoolHunkRanges::try_from(file.0))
        else {
            return Self(HashSet::new());
        };
        Self(
            ranges
                .0
                .iter()
                .flat_map(|r| r.new_start..r.new_start.saturating_add(r.new_count))
                .collect(),
        )
    }
}
