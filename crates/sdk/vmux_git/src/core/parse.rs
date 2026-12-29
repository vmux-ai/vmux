use std::collections::{HashMap, HashSet};

#[cfg(any(feature = "ui", test))]
pub(crate) use vmux_diff::GitDiffPath as DiffHeaderPath;
pub(crate) use vmux_diff::{HunkRange, PatchSplit as HunkPatches};
use vmux_diff::{UnifiedDiff, UnifiedLineKind};

use crate::event::{DiffKind, DiffLine, FileEntry, FileStatus, StyledSpan};

#[cfg(test)]
pub struct ParsedStatus {
    pub branch: String,
    pub ahead: u32,
    pub behind: u32,
    pub has_upstream: bool,
    pub file_status: FileStatus,
    pub staged_count: u32,
}

const ADD_FG: [u8; 3] = [80, 200, 120];
const REM_FG: [u8; 3] = [220, 80, 80];
const CTX_FG: [u8; 3] = [200, 200, 200];
const HUNK_FG: [u8; 3] = [120, 140, 170];

#[derive(Default)]
pub struct ParsedStatuses {
    pub branch: String,
    pub upstream: String,
    pub ahead: u32,
    pub behind: u32,
    pub has_upstream: bool,
    pub staged_count: u32,
    file_statuses: HashMap<Vec<u8>, FileStatus>,
    file_entries: Vec<FileEntry>,
}

struct PorcelainEntry<'a> {
    path: &'a [u8],
    previous_path: Option<&'a [u8]>,
    status: FileStatus,
    staged: bool,
    unstaged: bool,
}

struct RecordedPorcelainEntry;

impl From<(&mut ParsedStatuses, PorcelainEntry<'_>)> for RecordedPorcelainEntry {
    fn from((parsed, entry): (&mut ParsedStatuses, PorcelainEntry<'_>)) -> Self {
        if !entry.path.is_empty() {
            parsed
                .file_statuses
                .insert(entry.path.to_vec(), entry.status);
            parsed.file_entries.push(FileEntry {
                path: String::from_utf8_lossy(entry.path).into_owned(),
                path_bytes: entry.path.to_vec(),
                previous_path: entry
                    .previous_path
                    .map(|path| String::from_utf8_lossy(path).into_owned()),
                previous_path_bytes: entry.previous_path.map(<[u8]>::to_vec),
                status: entry.status,
                staged: entry.staged,
                unstaged: entry.unstaged,
            });
        }
        Self
    }
}

struct TrackedPorcelainRecord<'a> {
    record: &'a [u8],
    rest: &'a [u8],
    tokens: usize,
    previous: Option<&'a [u8]>,
}

impl From<(&mut ParsedStatuses, TrackedPorcelainRecord<'_>)> for RecordedPorcelainEntry {
    fn from((parsed, tracked): (&mut ParsedStatuses, TrackedPorcelainRecord<'_>)) -> Self {
        let xy = tracked
            .rest
            .split(|byte| byte.is_ascii_whitespace())
            .next()
            .unwrap_or(b"..");
        let staged_byte = xy.first().copied().unwrap_or(b'.');
        let unstaged_byte = xy.get(1).copied().unwrap_or(b'.');
        let staged = staged_byte != b'.';
        let unstaged = unstaged_byte != b'.';
        if staged {
            parsed.staged_count += 1;
        }
        let status = match (staged_byte, unstaged_byte) {
            (b'.', b'D') | (b'D', _) => FileStatus::Deleted,
            _ if staged && unstaged => FileStatus::StagedModified,
            _ if staged => FileStatus::Staged,
            _ if unstaged => FileStatus::Modified,
            _ => FileStatus::Clean,
        };
        let path = tracked
            .record
            .splitn(tracked.tokens + 1, |byte| *byte == b' ')
            .nth(tracked.tokens)
            .unwrap_or_default();
        Self::from((
            parsed,
            PorcelainEntry {
                path,
                previous_path: tracked.previous,
                status,
                staged,
                unstaged,
            },
        ))
    }
}

impl ParsedStatuses {
    pub fn file_status(&self, target_rel: &[u8]) -> FileStatus {
        self.file_statuses
            .get(target_rel)
            .copied()
            .unwrap_or(FileStatus::Clean)
    }

    pub fn parse(out: &[u8]) -> Self {
        let mut parsed = Self::default();
        let mut records = out.split(|byte| *byte == 0);
        while let Some(record) = records.next() {
            if let Some(rest) = record.strip_prefix(b"# branch.head ") {
                parsed.branch = String::from_utf8_lossy(rest).trim().to_string();
            } else if let Some(rest) = record.strip_prefix(b"# branch.upstream ") {
                parsed.upstream = String::from_utf8_lossy(rest).trim().to_string();
                parsed.has_upstream = true;
            } else if let Some(rest) = record.strip_prefix(b"# branch.ab ") {
                for token in rest.split(|byte| byte.is_ascii_whitespace()) {
                    if let Some(value) = token.strip_prefix(b"+") {
                        parsed.ahead = String::from_utf8_lossy(value).parse().unwrap_or(0);
                    } else if let Some(value) = token.strip_prefix(b"-") {
                        parsed.behind = String::from_utf8_lossy(value).parse().unwrap_or(0);
                    }
                }
            } else if let Some(rest) = record.strip_prefix(b"1 ") {
                let _ = RecordedPorcelainEntry::from((
                    &mut parsed,
                    TrackedPorcelainRecord {
                        record,
                        rest,
                        tokens: 8,
                        previous: None,
                    },
                ));
            } else if let Some(rest) = record.strip_prefix(b"2 ") {
                let previous = records.next().filter(|path| !path.is_empty());
                let _ = RecordedPorcelainEntry::from((
                    &mut parsed,
                    TrackedPorcelainRecord {
                        record,
                        rest,
                        tokens: 9,
                        previous,
                    },
                ));
            } else if record.starts_with(b"u ") {
                let path = record
                    .splitn(11, |byte| *byte == b' ')
                    .nth(10)
                    .unwrap_or_default();
                let _ = RecordedPorcelainEntry::from((
                    &mut parsed,
                    PorcelainEntry {
                        path,
                        previous_path: None,
                        status: FileStatus::Conflicted,
                        staged: true,
                        unstaged: true,
                    },
                ));
            } else if let Some(path) = record.strip_prefix(b"? ") {
                let _ = RecordedPorcelainEntry::from((
                    &mut parsed,
                    PorcelainEntry {
                        path,
                        previous_path: None,
                        status: FileStatus::Untracked,
                        staged: false,
                        unstaged: true,
                    },
                ));
            }
        }
        parsed
    }

    pub fn changed_paths(out: &[u8]) -> HashSet<String> {
        HashMap::<String, FileStatus>::from(Self::parse(out))
            .into_keys()
            .collect()
    }
}

#[cfg(test)]
impl ParsedStatus {
    pub fn parse(out: &[u8], target_rel: &[u8]) -> Self {
        let parsed = ParsedStatuses::parse(out);
        let file_status = parsed.file_status(target_rel);
        Self {
            branch: parsed.branch,
            ahead: parsed.ahead,
            behind: parsed.behind,
            has_upstream: parsed.has_upstream,
            file_status,
            staged_count: parsed.staged_count,
        }
    }
}

pub(crate) struct SourceSpans(pub(crate) Vec<StyledSpan>);

impl From<&str> for SourceSpans {
    fn from(text: &str) -> Self {
        Self(vec![StyledSpan {
            text: text.to_string(),
            light_fg: CTX_FG,
            dark_fg: CTX_FG,
            bold: false,
            italic: false,
        }])
    }
}

pub(crate) struct HunkIndex(pub(crate) Option<u32>);

impl From<(&[HunkRange], DiffKind, Option<u32>, Option<u32>)> for HunkIndex {
    fn from(
        (ranges, kind, old_no, new_no): (&[HunkRange], DiffKind, Option<u32>, Option<u32>),
    ) -> Self {
        let line = match kind {
            DiffKind::Add => new_no,
            DiffKind::Remove => old_no,
            _ => None,
        };
        let Some(line) = line else {
            return Self(None);
        };
        Self(
            ranges
                .iter()
                .position(|range| match kind {
                    DiffKind::Add => {
                        line >= range.new_start
                            && line < range.new_start.saturating_add(range.new_count)
                    }
                    DiffKind::Remove => {
                        line >= range.old_start
                            && line < range.old_start.saturating_add(range.old_count)
                    }
                    _ => false,
                })
                .map(|index| index as u32),
        )
    }
}

pub(crate) struct ParsedDiffLines(pub(crate) Vec<DiffLine>);

impl From<(&str, bool)> for ParsedDiffLines {
    fn from((text, include_single_file): (&str, bool)) -> Self {
        Self(
            UnifiedDiff::from((text, include_single_file))
                .lines
                .into_iter()
                .map(|line| {
                    let (kind, fg) = match line.kind {
                        UnifiedLineKind::FileHeader | UnifiedLineKind::HunkHeader => {
                            (DiffKind::Hunk, HUNK_FG)
                        }
                        UnifiedLineKind::Add => (DiffKind::Add, ADD_FG),
                        UnifiedLineKind::Remove => (DiffKind::Remove, REM_FG),
                        UnifiedLineKind::Context => (DiffKind::Context, CTX_FG),
                    };
                    DiffLine {
                        kind,
                        old_no: line.old_line,
                        new_no: line.new_line,
                        hunk: None,
                        spans: vec![StyledSpan {
                            text: line.text,
                            light_fg: fg,
                            dark_fg: fg,
                            bold: false,
                            italic: false,
                        }],
                    }
                })
                .collect(),
        )
    }
}

pub(crate) struct DiffWindowSlice(pub(crate) u32, pub(crate) Vec<DiffLine>);

impl From<(&[DiffLine], u32, u32)> for DiffWindowSlice {
    fn from((lines, top_line, rows): (&[DiffLine], u32, u32)) -> Self {
        let total = lines.len() as u32;
        let start = top_line.min(total) as usize;
        let end = top_line.saturating_add(rows).min(total) as usize;
        Self(total, lines[start..end].to_vec())
    }
}

impl From<ParsedStatuses> for HashMap<String, FileStatus> {
    fn from(value: ParsedStatuses) -> Self {
        value
            .file_statuses
            .into_iter()
            .map(|(path, status)| (String::from_utf8_lossy(&path).into_owned(), status))
            .collect()
    }
}

impl From<ParsedStatuses> for Vec<FileEntry> {
    fn from(value: ParsedStatuses) -> Self {
        value.file_entries
    }
}

#[cfg(test)]
mod diff_tests {
    use super::*;

    const DIFF: &str = "diff --git a/f.rs b/f.rs\nindex 1..2 100644\n--- a/f.rs\n+++ b/f.rs\n@@ -1,3 +1,3 @@\n fn main() {\n-    let x = 1;\n+    let x = 2;\n }\n";

    #[test]
    fn skips_file_headers() {
        let lines = ParsedDiffLines::from((DIFF, false)).0;
        assert!(
            !lines
                .iter()
                .any(|l| l.spans[0].text.starts_with("diff --git"))
        );
        assert!(!lines.iter().any(|l| l.spans[0].text.starts_with("+++")));
    }

    #[test]
    fn classifies_kinds_and_numbers() {
        let lines = ParsedDiffLines::from((DIFF, false)).0;
        let hunk = &lines[0];
        assert!(matches!(hunk.kind, DiffKind::Hunk));

        let ctx = &lines[1];
        assert!(matches!(ctx.kind, DiffKind::Context));
        assert_eq!(ctx.old_no, Some(1));
        assert_eq!(ctx.new_no, Some(1));

        let rem = &lines[2];
        assert!(matches!(rem.kind, DiffKind::Remove));
        assert_eq!(rem.old_no, Some(2));
        assert_eq!(rem.new_no, None);

        let add = &lines[3];
        assert!(matches!(add.kind, DiffKind::Add));
        assert_eq!(add.old_no, None);
        assert_eq!(add.new_no, Some(2));
    }

    #[test]
    fn empty_diff_yields_no_lines() {
        assert!(ParsedDiffLines::from(("", false)).0.is_empty());
    }

    #[test]
    fn separates_multiple_files_without_rendering_git_headers_as_code() {
        let diff = format!("{DIFF}{}", DIFF.replace("f.rs", "g.rs"));
        let lines = ParsedDiffLines::from((diff.as_str(), false)).0;
        let files = lines
            .iter()
            .filter(|line| matches!(line.kind, DiffKind::Hunk))
            .filter_map(|line| line.spans.first())
            .map(|span| span.text.as_str())
            .filter(|text| !text.starts_with("@@"))
            .collect::<Vec<_>>();
        assert_eq!(files, vec!["f.rs", "g.rs"]);
        assert!(!lines.iter().any(|line| {
            line.spans
                .first()
                .is_some_and(|span| span.text.starts_with("index "))
        }));
    }

    #[test]
    fn review_diff_identifies_its_only_file() {
        let lines = ParsedDiffLines::from((DIFF, true)).0;
        assert_eq!(lines[0].file_path(), Some("f.rs"));
    }
}

#[cfg(test)]
mod porcelain_tests {
    use super::*;

    const OUT: &[u8] = concat!(
        "# branch.oid abc123\0",
        "# branch.head main\0",
        "# branch.upstream origin/main\0",
        "# branch.ab +2 -1\0",
        "1 .M N... 100644 100644 100644 aaa bbb src/main.rs\0",
        "1 M. N... 100644 100644 100644 ccc ddd src/lib.rs\0",
        "? notes.txt\0",
    )
    .as_bytes();

    #[test]
    fn parses_branch_and_ahead_behind() {
        let p = ParsedStatus::parse(OUT, b"src/main.rs");
        assert_eq!(p.branch, "main");
        assert_eq!(p.ahead, 2);
        assert_eq!(p.behind, 1);
        assert!(p.has_upstream);
    }

    #[test]
    fn target_unstaged_modified() {
        assert_eq!(
            ParsedStatus::parse(OUT, b"src/main.rs").file_status,
            FileStatus::Modified
        );
    }

    #[test]
    fn target_staged() {
        assert_eq!(
            ParsedStatus::parse(OUT, b"src/lib.rs").file_status,
            FileStatus::Staged
        );
    }

    #[test]
    fn target_untracked() {
        assert_eq!(
            ParsedStatus::parse(OUT, b"notes.txt").file_status,
            FileStatus::Untracked
        );
    }

    #[test]
    fn target_clean_when_absent() {
        assert_eq!(
            ParsedStatus::parse(OUT, b"README.md").file_status,
            FileStatus::Clean
        );
    }

    #[test]
    fn staged_count_counts_staged_column() {
        assert_eq!(ParsedStatus::parse(OUT, b"src/main.rs").staged_count, 1);
    }

    #[test]
    fn no_upstream_header() {
        let out = b"# branch.head feature\0";
        let p = ParsedStatus::parse(out, b"x");
        assert!(!p.has_upstream);
        assert_eq!(p.ahead, 0);
        assert_eq!(p.behind, 0);
    }

    #[test]
    fn changed_paths_collects_all_entry_kinds() {
        let out = b"# branch.head main\0\
1 .M N... 100644 100644 100644 aaa bbb src/main.rs\0\
1 M. N... 100644 100644 100644 ccc ddd src/lib.rs\0\
2 R. N... 100644 100644 100644 eee fff R100 new.rs\0old.rs\0\
u UU N... 100644 100644 100644 100644 ggg hhh iii conflict.rs\0\
? notes.txt\0";
        let set = ParsedStatuses::changed_paths(out);
        assert!(set.contains("src/main.rs"));
        assert!(set.contains("src/lib.rs"));
        assert!(set.contains("new.rs"));
        assert!(!set.contains("old.rs"));
        assert!(set.contains("conflict.rs"));
        assert!(set.contains("notes.txt"));
        assert_eq!(set.len(), 5);
    }

    #[test]
    fn preserves_special_pathnames_and_rename_sources() {
        let path = "dir/tab\tline\nquote\"slash\\name ";
        let previous = "old\tname\n";
        let out = format!("2 R. N... 100644 100644 100644 aaa bbb R100 {path}\0{previous}\0");
        let entries = Vec::<FileEntry>::from(ParsedStatuses::parse(out.as_bytes()));

        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].path, path);
        assert_eq!(entries[0].path_bytes, path.as_bytes());
        assert_eq!(entries[0].previous_path.as_deref(), Some(previous));
        assert_eq!(
            entries[0].previous_path_bytes.as_deref(),
            Some(previous.as_bytes())
        );
    }

    #[test]
    fn preserves_non_utf8_pathname_bytes() {
        let path = b"bad-\x80-name.txt";
        let mut out = b"? ".to_vec();
        out.extend_from_slice(path);
        out.push(0);

        let entries = Vec::<FileEntry>::from(ParsedStatuses::parse(&out));

        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].path_bytes, path);
        assert_eq!(entries[0].path, "bad-\u{fffd}-name.txt");
    }
}

#[cfg(test)]
mod window_tests {
    use super::*;

    fn lines(n: u32) -> Vec<DiffLine> {
        (0..n)
            .map(|i| DiffLine {
                kind: DiffKind::Context,
                old_no: Some(i),
                new_no: Some(i),
                hunk: None,
                spans: vec![],
            })
            .collect()
    }

    #[test]
    fn returns_total_and_slice() {
        let sample = lines(10);
        let DiffWindowSlice(total, win) = DiffWindowSlice::from((sample.as_slice(), 2, 3));
        assert_eq!(total, 10);
        assert_eq!(win.len(), 3);
        assert_eq!(win[0].old_no, Some(2));
    }

    #[test]
    fn clamps_at_bottom() {
        let sample = lines(10);
        let DiffWindowSlice(total, win) = DiffWindowSlice::from((sample.as_slice(), 8, 5));
        assert_eq!(total, 10);
        assert_eq!(win.len(), 2);
    }

    #[test]
    fn top_past_end_is_empty() {
        let sample = lines(3);
        let DiffWindowSlice(_, win) = DiffWindowSlice::from((sample.as_slice(), 99, 5));
        assert!(win.is_empty());
    }

    #[test]
    fn empty_input() {
        let DiffWindowSlice(total, win) = DiffWindowSlice::from((&[][..], 0, 5));
        assert_eq!(total, 0);
        assert!(win.is_empty());
    }

    #[test]
    fn diff_header_path_handles_mixed_spaces_and_c_quoting() {
        let trailing =
            DiffHeaderPath::try_from(r#"diff --git a/my dir/old.txt "b/my dir/new\tfile.txt""#)
                .unwrap();
        assert_eq!(trailing.0, "my dir/new\tfile.txt");

        let leading =
            DiffHeaderPath::try_from(r#"diff --git "a/old\tfile.txt" b/my dir/new.txt"#).unwrap();
        assert_eq!(leading.0, "my dir/new.txt");

        let left = DiffHeaderPath::format_segment("a/", "dir/has \"quote\"\nline.txt");
        let right = DiffHeaderPath::format_segment("b/", "dir/has \"quote\"\nline.txt");
        let round_trip =
            DiffHeaderPath::try_from(format!("diff --git {left} {right}").as_str()).unwrap();
        assert_eq!(round_trip.0, "dir/has \"quote\"\nline.txt");
    }
}
