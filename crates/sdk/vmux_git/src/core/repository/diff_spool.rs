use std::collections::HashSet;
use std::path::Path;
use std::process::Command;

use crate::core::command::GitCommand;

use super::GitError;
use super::review_diff::DiffFileContent;

#[derive(Clone, Copy)]
pub(super) struct DiffSpool<'a>(pub(super) &'a Path);

impl DiffSpool<'_> {
    pub(super) fn text(
        self,
        target: &Path,
        cached: bool,
        context: u32,
    ) -> Result<String, GitError> {
        let mut command = self.command(target, cached, context);
        let output = GitCommand::output(&mut command)?;
        if output.status.success() {
            return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
        }
        Err(GitError(
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        ))
    }

    pub(super) fn spool(
        self,
        target: &Path,
        cached: bool,
        context: u32,
    ) -> Result<tempfile::NamedTempFile, GitError> {
        let mut command = self.command(target, cached, context);
        GitCommand::spool(&mut command)
    }

    pub(super) fn command(self, target: &Path, cached: bool, context: u32) -> Command {
        let unified = format!("--unified={context}");
        let mut command = GitCommand::literal(self.0);
        command
            .arg("diff")
            .arg("--no-ext-diff")
            .arg("--no-textconv");
        if cached {
            command.arg("--cached");
        }
        command.arg(&unified).arg("--").arg(target);
        command
    }

    pub(super) fn staged_lines(self, target: &Path) -> HashSet<u32> {
        let Ok(ranges) = self
            .spool(target, true, 0)
            .and_then(DiffFileContent::read_hunk_ranges)
        else {
            return HashSet::new();
        };
        ranges
            .iter()
            .flat_map(|r| r.new_start..r.new_start.saturating_add(r.new_count))
            .collect()
    }
}
