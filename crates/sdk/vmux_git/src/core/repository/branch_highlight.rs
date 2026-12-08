use std::path::{Path, PathBuf};

use crate::core::highlight::Highlighter;
use crate::core::parse;
use crate::core::worktree::{CheckoutInfo, SubmoduleCheckout};
use crate::driver::{GitCommand, GitFsIo};
use crate::event::{DiffKind, DiffLine};

use super::review_diff::DiffFileContent;
use super::{GitError, GitRepository, GitRepositoryOps};

impl GitRepositoryOps<'_> {
    pub(super) fn read_diff_file(&self, path: &Path) -> Result<DiffFileContent, GitError> {
        if !Self::safe_relative_path(path) {
            return Err(GitError("invalid branch diff path".to_string()));
        }
        let root = self
            .0
            .0
            .canonicalize()
            .map_err(|error| GitError(format!("failed to resolve repository: {error}")))?;
        let absolute = self.0.0.join(path);
        let parent = absolute
            .parent()
            .ok_or_else(|| GitError("invalid branch diff path".to_string()))?
            .canonicalize()
            .map_err(|error| GitError(format!("failed to resolve file parent: {error}")))?;
        if !parent.starts_with(&root) {
            return Err(GitError("branch diff path escapes repository".to_string()));
        }
        match GitFsIo::read_regular_file(&absolute, GitCommand::MAX_DIFF_FILE_BYTES)? {
            Ok(bytes) => Ok(DiffFileContent::from_text(
                String::from_utf8_lossy(&bytes).into_owned(),
            )),
            Err(size) => Ok(DiffFileContent::too_large(size)),
        }
    }

    pub(super) fn safe_relative_path(path: &Path) -> bool {
        !path.as_os_str().is_empty()
            && path.components().all(|component| {
                matches!(
                    component,
                    std::path::Component::Normal(_) | std::path::Component::CurDir
                )
            })
    }

    pub(super) fn branch_submodules(&self) -> Vec<(PathBuf, GitRepository, String)> {
        SubmoduleCheckout::list(&self.0.0)
            .into_iter()
            .map(|submodule| {
                (
                    submodule.relative().to_path_buf(),
                    GitRepository::at(submodule.root()),
                    submodule.branch().to_string(),
                )
            })
            .collect()
    }

    pub(super) fn branch_checkout(&self, reference: &str) -> Option<GitRepository> {
        let checkout = CheckoutInfo::try_from(self.0.0.as_path()).ok()?;
        let root = self.0.0.canonicalize().ok()?;
        let holder = checkout
            .branch_holders()
            .ok()?
            .into_iter()
            .find(|holder| holder.branch == reference)?;
        let path = holder.checkout?.canonicalize().ok()?;
        (path != root).then(|| GitRepository::at(path))
    }
}

#[derive(Clone, Copy)]
pub(super) struct GitRepositoryHighlight<'a>(pub(super) &'a GitRepository);

impl GitRepositoryHighlight<'_> {
    pub(super) fn highlight_diff(&self, stdout: &str) -> Vec<DiffLine> {
        let lines = self.parse_diff(stdout);
        self.highlight_diff_lines(lines)
    }

    fn parse_diff(&self, stdout: &str) -> Vec<DiffLine> {
        parse::DiffParser::parse_review(stdout)
    }

    fn highlight_diff_lines(&self, mut lines: Vec<DiffLine>) -> Vec<DiffLine> {
        let mut path = PathBuf::new();
        self.highlight_diff_slice(&mut lines, &mut path);
        lines
    }

    #[cfg(test)]
    pub(crate) fn highlight_diff_window(
        &self,
        source: &[DiffLine],
        top_line: u32,
        rows: u32,
    ) -> (u32, Vec<DiffLine>) {
        let total = u32::try_from(source.len()).unwrap_or(u32::MAX);
        let start = top_line.min(total) as usize;
        let end = top_line.saturating_add(rows).min(total) as usize;
        let mut path = source[..start]
            .iter()
            .rev()
            .find_map(Self::diff_line_path)
            .map(|path| self.0.0.join(path))
            .unwrap_or_default();
        let mut lines = source[start..end].to_vec();
        self.highlight_diff_slice(&mut lines, &mut path);
        (total, lines)
    }

    fn highlight_diff_slice(&self, lines: &mut [DiffLine], path: &mut PathBuf) {
        for (index, line) in lines.iter_mut().enumerate() {
            if index % 256 == 0 && vmux_job::blocking::BlockingCancellation::canceled() {
                break;
            }
            let text = line
                .spans
                .first()
                .map(|span| span.text.clone())
                .unwrap_or_default();
            if matches!(line.kind, DiffKind::Hunk) {
                if !text.starts_with("@@") && !text.is_empty() {
                    *path = self.0.0.join(&text);
                }
                continue;
            }
            line.spans = Highlighter::line(&text, path);
        }
    }

    #[cfg(test)]
    fn diff_line_path(line: &DiffLine) -> Option<&str> {
        if !matches!(line.kind, DiffKind::Hunk) {
            return None;
        }
        let text = line.spans.first()?.text.as_str();
        (!text.starts_with("@@") && !text.is_empty()).then_some(text)
    }
}
