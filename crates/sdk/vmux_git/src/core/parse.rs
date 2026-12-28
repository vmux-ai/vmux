use std::collections::{HashMap, HashSet};

#[cfg(any(feature = "ui", test))]
pub(crate) use vmux_diff::GitDiffPath as DiffHeaderPath;
pub(crate) use vmux_diff::{HunkRange, PatchSplit as HunkPatches};
use vmux_diff::{UnifiedDiff, UnifiedLineKind};

use crate::event::{DiffKind, DiffLine, FileStatus, GitFileEntry, StyledSpan};

#[cfg(test)]
pub struct ParsedStatus {
    pub branch: String,
    pub ahead: u32,
    pub behind: u32,
    pub has_upstream: bool,
    pub file_status: FileStatus,
    pub staged_count: u32,
}

pub struct ParsedStatuses {
    pub branch: String,
    pub upstream: String,
    pub ahead: u32,
    pub behind: u32,
    pub has_upstream: bool,
    pub staged_count: u32,
    file_statuses: HashMap<Vec<u8>, FileStatus>,
    file_entries: Vec<GitFileEntry>,
}

impl ParsedStatuses {
    pub fn file_status(&self, target_rel: &[u8]) -> FileStatus {
        self.file_statuses
            .get(target_rel)
            .copied()
            .unwrap_or(FileStatus::Clean)
    }

    fn entry_path(record: &[u8], kind_tokens: usize) -> &[u8] {
        record
            .splitn(kind_tokens + 1, |byte| *byte == b' ')
            .nth(kind_tokens)
            .unwrap_or_default()
    }

    fn xy_status(xy: &[u8]) -> FileStatus {
        let staged = xy.first().copied().unwrap_or(b'.');
        let unstaged = xy.get(1).copied().unwrap_or(b'.');
        match (staged, unstaged) {
            (b'.', b'D') | (b'D', _) => FileStatus::Deleted,
            (staged, unstaged) if staged != b'.' && unstaged != b'.' => FileStatus::StagedModified,
            (staged, b'.') if staged != b'.' => FileStatus::Staged,
            (b'.', unstaged) if unstaged != b'.' => FileStatus::Modified,
            _ => FileStatus::Clean,
        }
    }

    fn display_path(path: &[u8]) -> String {
        String::from_utf8_lossy(path).into_owned()
    }

    fn staged_and_unstaged(xy: &[u8]) -> (bool, bool) {
        (
            xy.first().is_some_and(|value| *value != b'.'),
            xy.get(1).is_some_and(|value| *value != b'.'),
        )
    }

    fn push_entry(
        &mut self,
        path: &[u8],
        previous_path: Option<&[u8]>,
        status: FileStatus,
        staged: bool,
        unstaged: bool,
    ) {
        if path.is_empty() {
            return;
        }
        self.file_statuses.insert(path.to_vec(), status);
        self.file_entries.push(GitFileEntry {
            path: Self::display_path(path),
            path_bytes: path.to_vec(),
            previous_path: previous_path.map(Self::display_path),
            previous_path_bytes: previous_path.map(<[u8]>::to_vec),
            status,
            staged,
            unstaged,
        });
    }

    fn apply_tracked(
        &mut self,
        record: &[u8],
        rest: &[u8],
        tokens: usize,
        previous: Option<&[u8]>,
    ) {
        let xy = rest
            .split(|byte| byte.is_ascii_whitespace())
            .next()
            .unwrap_or(b"..");
        if xy.first().is_some_and(|value| *value != b'.') {
            self.staged_count += 1;
        }
        let path = Self::entry_path(record, tokens);
        let status = Self::xy_status(xy);
        let (staged, unstaged) = Self::staged_and_unstaged(xy);
        self.push_entry(path, previous, status, staged, unstaged);
    }

    pub fn parse(out: &[u8]) -> Self {
        let mut parsed = Self {
            branch: String::new(),
            upstream: String::new(),
            ahead: 0,
            behind: 0,
            has_upstream: false,
            staged_count: 0,
            file_statuses: HashMap::new(),
            file_entries: Vec::new(),
        };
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
                parsed.apply_tracked(record, rest, 8, None);
            } else if let Some(rest) = record.strip_prefix(b"2 ") {
                let previous = records.next().filter(|path| !path.is_empty());
                parsed.apply_tracked(record, rest, 9, previous);
            } else if record.starts_with(b"u ") {
                let path = Self::entry_path(record, 10);
                parsed.push_entry(path, None, FileStatus::Conflicted, true, true);
            } else if let Some(path) = record.strip_prefix(b"? ") {
                parsed.push_entry(path, None, FileStatus::Untracked, false, true);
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

pub struct DiffParser<'a>(pub &'a str);

impl DiffParser<'_> {
    const ADD: [u8; 3] = [80, 200, 120];
    const REM: [u8; 3] = [220, 80, 80];
    const CTX: [u8; 3] = [200, 200, 200];
    const HUNK: [u8; 3] = [120, 140, 170];

    fn spans(&self, fg: [u8; 3]) -> Vec<StyledSpan> {
        vec![StyledSpan {
            text: self.0.to_string(),
            light_fg: fg,
            dark_fg: fg,
            bold: false,
            italic: false,
        }]
    }

    pub(crate) fn source_spans(&self) -> Vec<StyledSpan> {
        self.spans([200, 200, 200])
    }

    pub(crate) fn hunk_index(
        ranges: &[HunkRange],
        kind: DiffKind,
        old_no: Option<u32>,
        new_no: Option<u32>,
    ) -> Option<u32> {
        let line = match kind {
            DiffKind::Add => new_no?,
            DiffKind::Remove => old_no?,
            _ => return None,
        };
        ranges
            .iter()
            .position(|range| match kind {
                DiffKind::Add => range.contains_new(line),
                DiffKind::Remove => range.contains_old(line),
                _ => false,
            })
            .map(|index| index as u32)
    }

    #[cfg(test)]
    pub fn parse(&self) -> Vec<DiffLine> {
        self.parse_with_file_headers(false)
    }

    pub fn parse_review(&self) -> Vec<DiffLine> {
        self.parse_with_file_headers(true)
    }

    fn parse_with_file_headers(&self, include_single_file: bool) -> Vec<DiffLine> {
        UnifiedDiff::parse(self.0, include_single_file)
            .lines
            .into_iter()
            .map(|line| {
                let (kind, fg) = match line.kind {
                    UnifiedLineKind::FileHeader | UnifiedLineKind::HunkHeader => {
                        (DiffKind::Hunk, Self::HUNK)
                    }
                    UnifiedLineKind::Add => (DiffKind::Add, Self::ADD),
                    UnifiedLineKind::Remove => (DiffKind::Remove, Self::REM),
                    UnifiedLineKind::Context => (DiffKind::Context, Self::CTX),
                };
                DiffLine {
                    kind,
                    old_no: line.old_line,
                    new_no: line.new_line,
                    hunk: None,
                    spans: DiffParser(&line.text).spans(fg),
                }
            })
            .collect()
    }
}

pub struct DiffWindow<'a>(pub &'a [DiffLine]);

impl DiffWindow<'_> {
    pub fn slice(&self, top_line: u32, rows: u32) -> (u32, Vec<DiffLine>) {
        let total = self.0.len() as u32;
        let start = top_line.min(total) as usize;
        let end = (top_line.saturating_add(rows)).min(total) as usize;
        (total, self.0[start..end].to_vec())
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

impl From<ParsedStatuses> for Vec<GitFileEntry> {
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
        let lines = DiffParser(DIFF).parse();
        assert!(
            !lines
                .iter()
                .any(|l| l.spans[0].text.starts_with("diff --git"))
        );
        assert!(!lines.iter().any(|l| l.spans[0].text.starts_with("+++")));
    }

    #[test]
    fn classifies_kinds_and_numbers() {
        let lines = DiffParser(DIFF).parse();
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
        assert!(DiffParser("").parse().is_empty());
    }

    #[test]
    fn separates_multiple_files_without_rendering_git_headers_as_code() {
        let diff = format!("{DIFF}{}", DIFF.replace("f.rs", "g.rs"));
        let lines = DiffParser(&diff).parse();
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
        let lines = DiffParser(DIFF).parse_review();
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
        let entries = Vec::<GitFileEntry>::from(ParsedStatuses::parse(out.as_bytes()));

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

        let entries = Vec::<GitFileEntry>::from(ParsedStatuses::parse(&out));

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
        let (total, win) = DiffWindow(&sample).slice(2, 3);
        assert_eq!(total, 10);
        assert_eq!(win.len(), 3);
        assert_eq!(win[0].old_no, Some(2));
    }

    #[test]
    fn clamps_at_bottom() {
        let sample = lines(10);
        let (total, win) = DiffWindow(&sample).slice(8, 5);
        assert_eq!(total, 10);
        assert_eq!(win.len(), 2);
    }

    #[test]
    fn top_past_end_is_empty() {
        let sample = lines(3);
        let (_, win) = DiffWindow(&sample).slice(99, 5);
        assert!(win.is_empty());
    }

    #[test]
    fn empty_input() {
        let (total, win) = DiffWindow(&[]).slice(0, 5);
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
