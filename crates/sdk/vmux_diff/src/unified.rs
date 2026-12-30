use std::fmt;

use similar::{ChangeTag, TextDiff};

use crate::git_path::GitDiffPath;
use crate::hunk::HunkRange;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UnifiedLineKind {
    FileHeader,
    HunkHeader,
    Context,
    Add,
    Remove,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnifiedDiffLine {
    pub kind: UnifiedLineKind,
    pub old_line: Option<u32>,
    pub new_line: Option<u32>,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UnifiedDiff {
    pub lines: Vec<UnifiedDiffLine>,
}

impl From<(&str, bool)> for UnifiedDiff {
    fn from((diff, include_single_file_header): (&str, bool)) -> Self {
        let mut lines = Vec::new();
        let (mut old_no, mut new_no, mut saw_hunk) = (0u32, 0u32, false);
        let show_file_headers = include_single_file_header
            || diff.lines().filter(|l| l.starts_with("diff --git")).count() > 1;
        for raw in diff.lines() {
            if raw.starts_with("\\ No newline") {
                continue;
            }
            if let Ok(path) = GitDiffPath::try_from(raw) {
                (saw_hunk, old_no, new_no) = (false, 0, 0);
                if show_file_headers {
                    lines.push(UnifiedDiffLine {
                        kind: UnifiedLineKind::FileHeader,
                        old_line: None,
                        new_line: None,
                        text: path.0,
                    });
                }
                continue;
            }
            if raw.starts_with("@@") {
                saw_hunk = true;
                if let Ok(range) = HunkRange::try_from(raw) {
                    (old_no, new_no) = (range.old_start, range.new_start);
                }
                lines.push(UnifiedDiffLine {
                    kind: UnifiedLineKind::HunkHeader,
                    old_line: None,
                    new_line: None,
                    text: raw.to_string(),
                });
                continue;
            }
            if !saw_hunk {
                continue;
            }
            let (kind, old_line, new_line, text) = if let Some(added) = raw.strip_prefix('+') {
                let line = new_no;
                new_no = new_no.saturating_add(1);
                (UnifiedLineKind::Add, None, Some(line), added)
            } else if let Some(removed) = raw.strip_prefix('-') {
                let line = old_no;
                old_no = old_no.saturating_add(1);
                (UnifiedLineKind::Remove, Some(line), None, removed)
            } else {
                let (o, n) = (old_no, new_no);
                old_no = old_no.saturating_add(1);
                new_no = new_no.saturating_add(1);
                (
                    UnifiedLineKind::Context,
                    Some(o),
                    Some(n),
                    raw.strip_prefix(' ').unwrap_or(raw),
                )
            };
            lines.push(UnifiedDiffLine {
                kind,
                old_line,
                new_line,
                text: text.to_string(),
            });
        }
        Self { lines }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PatchSplit {
    pub header: String,
    pub hunks: Vec<String>,
}

impl From<&str> for PatchSplit {
    fn from(diff: &str) -> Self {
        let mut header = String::new();
        let mut hunks: Vec<String> = Vec::new();
        for line in diff.split_inclusive('\n') {
            if line.starts_with("@@") {
                hunks.push(String::new());
            }
            let target = match hunks.last_mut() {
                Some(hunk) => hunk,
                None => &mut header,
            };
            target.push_str(line);
            if !line.ends_with('\n') {
                target.push('\n');
            }
        }
        Self { header, hunks }
    }
}

impl From<(&str, &str, &str)> for PatchSplit {
    fn from((display_path, old, new): (&str, &str, &str)) -> Self {
        let left = GitDiffPath::format_segment("a/", display_path);
        let right = GitDiffPath::format_segment("b/", display_path);
        let header = format!("diff --git {left} {right}\n--- {left}\n+++ {right}\n");
        let mut hunk = String::from("@@ -1 +1 @@\n");
        for change in TextDiff::from_lines(old, new).iter_all_changes() {
            let prefix = match change.tag() {
                ChangeTag::Equal => ' ',
                ChangeTag::Delete => '-',
                ChangeTag::Insert => '+',
            };
            hunk.push(prefix);
            hunk.push_str(change.value());
            if !change.value().ends_with('\n') {
                hunk.push('\n');
            }
        }
        Self {
            header,
            hunks: vec![hunk],
        }
    }
}

impl fmt::Display for PatchSplit {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.header)?;
        for hunk in &self.hunks {
            formatter.write_str(hunk)?;
        }
        Ok(())
    }
}

impl From<PatchSplit> for (String, Vec<String>) {
    fn from(value: PatchSplit) -> Self {
        (value.header, value.hunks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "diff --git a/f.rs b/f.rs\nindex 1..2 100644\n--- a/f.rs\n+++ b/f.rs\n@@ -1,3 +1,3 @@\n fn main() {\n-    let x = 1;\n+    let x = 2;\n }\n";

    #[test]
    fn parses_unified_diff_lines_and_headers() {
        let single = UnifiedDiff::from((SAMPLE, false));
        assert_eq!(single.lines[0].kind, UnifiedLineKind::HunkHeader);
        assert_eq!(single.lines[1].kind, UnifiedLineKind::Context);
        assert_eq!(single.lines[1].old_line, Some(1));
        assert_eq!(single.lines[2].kind, UnifiedLineKind::Remove);
        assert_eq!(single.lines[2].old_line, Some(2));
        assert_eq!(single.lines[3].kind, UnifiedLineKind::Add);
        assert_eq!(single.lines[3].new_line, Some(2));

        let with_header = UnifiedDiff::from((SAMPLE, true));
        assert_eq!(with_header.lines[0].kind, UnifiedLineKind::FileHeader);
        assert_eq!(with_header.lines[0].text, "f.rs");
    }

    #[test]
    fn formats_and_round_trips_unified_diff() {
        let formatted = TextDiff::from_lines("a\nb\nc\n", "a\nx\nc\n")
            .unified_diff()
            .context_radius(1)
            .header("a/demo.txt", "b/demo.txt")
            .to_string();
        assert!(formatted.contains("--- a/demo.txt"));
        assert!(formatted.contains("+++ b/demo.txt"));
        let parsed = UnifiedDiff::from((formatted.as_str(), false));
        assert!(
            parsed
                .lines
                .iter()
                .any(|line| line.kind == UnifiedLineKind::Remove && line.text == "b")
        );
        assert!(
            parsed
                .lines
                .iter()
                .any(|line| line.kind == UnifiedLineKind::Add && line.text == "x")
        );
    }

    #[test]
    fn writes_full_git_diff_and_splits_hunks() {
        let text = PatchSplit::from(("src/lib.rs", "a\nb", "a\nc")).to_string();
        assert!(text.starts_with("diff --git a/src/lib.rs b/src/lib.rs\n"));
        assert!(text.contains("\n-b\n+c\n"));

        let split = PatchSplit::from(text.as_str());
        assert!(split.header.contains("--- a/src/lib.rs"));
        assert_eq!(split.hunks.len(), 1);
        assert!(split.hunks[0].starts_with("@@ -1 +1 @@\n"));
    }
}
