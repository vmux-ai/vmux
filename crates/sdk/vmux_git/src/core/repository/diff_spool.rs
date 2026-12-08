use std::collections::HashSet;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use crate::core::parse;
use crate::driver::GitCommand;

use super::review_diff::{DiffFileContent, DiffSource, ReviewDiffDocument};
use super::{GitError, GitRepository, GitRepositoryOps};

impl GitRepositoryOps<'_> {
    pub(super) fn diff_text(
        &self,
        target: &Path,
        cached: bool,
        context: u32,
    ) -> Result<String, GitError> {
        let mut command = self.diff_command(target, cached, context);
        let output = GitCommand::output(&mut command)?;
        if output.status.success() {
            return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
        }
        Err(GitError(
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        ))
    }

    pub(super) fn diff_spool(
        &self,
        target: &Path,
        cached: bool,
        context: u32,
    ) -> Result<tempfile::NamedTempFile, GitError> {
        let mut command = self.diff_command(target, cached, context);
        GitCommand::spool(&mut command)
    }

    fn diff_command(&self, target: &Path, cached: bool, context: u32) -> Command {
        let unified = format!("--unified={context}");
        let mut command = GitCommand::literal(&self.0.0);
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

    pub(super) fn staged_lines(&self, target: &Path) -> HashSet<u32> {
        super::diff_spool::GitRepositoryRanges(self.0)
            .diff_ranges(target, true)
            .map(|ranges| {
                ranges
                    .iter()
                    .flat_map(|range| {
                        range.new_start..range.new_start.saturating_add(range.new_count)
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
}

#[derive(Clone, Copy)]
pub(super) struct GitRepositoryRanges<'a>(pub(super) &'a GitRepository);

impl GitRepositoryRanges<'_> {
    pub(super) fn diff_ranges(
        &self,
        target: &Path,
        cached: bool,
    ) -> Result<Vec<parse::HunkRange>, GitError> {
        let file = GitRepositoryOps(self.0).diff_spool(target, cached, 0)?;
        let opened = file
            .reopen()
            .map_err(|error| GitError(format!("failed to read diff spool: {error}")))?;
        let (mut reader, mut ranges, mut buf, mut index) =
            (BufReader::new(opened), Vec::new(), Vec::new(), 0usize);
        loop {
            if index.is_multiple_of(256) && vmux_job::blocking::BlockingCancellation::canceled() {
                return Err(GitError("git command canceled".to_string()));
            }
            buf.clear();
            let read = reader
                .read_until(b'\n', &mut buf)
                .map_err(|error| GitError(format!("failed to read diff spool: {error}")))?;
            if read == 0 {
                break;
            }
            let line = String::from_utf8_lossy(&buf);
            if let Some(range) = parse::HunkRange::parse(line.trim_end_matches(['\r', '\n'])) {
                ranges.push(range);
            }
            index += 1;
        }
        Ok(ranges)
    }

    pub(super) fn staged_only_source(
        &self,
        file: &Path,
        target: &Path,
        staged: HashSet<u32>,
    ) -> Result<DiffSource, GitError> {
        let ops = GitRepositoryOps(self.0);
        let staged_diff = ops.diff_spool(target, true, 100_000)?;
        let document = ReviewDiffDocument::read(staged_diff, true)?;
        if document.is_empty() {
            return Ok(DiffSource::Review(Arc::new(document)));
        }
        let Some(content) = ops
            .read_diff_file(target)
            .ok()
            .and_then(DiffFileContent::text)
        else {
            return Ok(DiffSource::Review(Arc::new(document)));
        };
        ops.content_diff_source(file, &content, &content, staged)
    }
}
