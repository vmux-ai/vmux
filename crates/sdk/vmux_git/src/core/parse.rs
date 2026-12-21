use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader};

use crate::core::GitError;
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

pub struct DiffParser;

impl DiffParser {
    const ADD: [u8; 3] = [80, 200, 120];
    const REM: [u8; 3] = [220, 80, 80];
    const CTX: [u8; 3] = [200, 200, 200];
    const HUNK: [u8; 3] = [120, 140, 170];

    fn spans(text: &str, fg: [u8; 3]) -> Vec<StyledSpan> {
        vec![StyledSpan {
            text: text.to_string(),
            light_fg: fg,
            dark_fg: fg,
            bold: false,
            italic: false,
        }]
    }

    pub(crate) fn source_spans(text: &str) -> Vec<StyledSpan> {
        Self::spans(text, [200, 200, 200])
    }

    pub(crate) fn hunk_start(line: &str) -> Option<(u32, u32)> {
        let body = line.strip_prefix("@@ ")?;
        let (ranges, _) = body.split_once(" @@")?;
        let mut parts = ranges.split_whitespace();
        let old = parts.next()?.strip_prefix('-')?;
        let new = parts.next()?.strip_prefix('+')?;
        let old_start = old.split(',').next()?.parse().ok()?;
        let new_start = new.split(',').next()?.parse().ok()?;
        Some((old_start, new_start))
    }

    #[cfg(test)]
    pub fn parse(diff: &str) -> Vec<DiffLine> {
        Self::parse_with_file_headers(diff, false)
    }

    pub fn parse_review(diff: &str) -> Vec<DiffLine> {
        Self::parse_with_file_headers(diff, true)
    }

    fn parse_with_file_headers(diff: &str, include_single_file: bool) -> Vec<DiffLine> {
        UnifiedDiffBody(diff).parse(include_single_file)
    }

    pub fn window(lines: &[DiffLine], top_line: u32, rows: u32) -> (u32, Vec<DiffLine>) {
        let total = lines.len() as u32;
        let start = top_line.min(total) as usize;
        let end = (top_line.saturating_add(rows)).min(total) as usize;
        (total, lines[start..end].to_vec())
    }
}

struct UnifiedDiffBody<'a>(&'a str);

impl UnifiedDiffBody<'_> {
    fn parse(&self, include_single_file: bool) -> Vec<DiffLine> {
        let diff = self.0;
        let mut lines = Vec::new();
        let mut old_no = 0u32;
        let mut new_no = 0u32;
        let mut saw_hunk = false;
        let show_file_headers = include_single_file
            || diff
                .lines()
                .filter(|line| line.starts_with("diff --git"))
                .count()
                > 1;

        for (index, raw) in diff.lines().enumerate() {
            if index % 256 == 0 && vmux_job::blocking::BlockingCancellation::canceled() {
                break;
            }
            if raw.starts_with("\\ No newline") {
                continue;
            }
            if let Ok(parse_path) = DiffHeaderPath::try_from(raw) {
                saw_hunk = false;
                old_no = 0;
                new_no = 0;
                if show_file_headers {
                    lines.push(DiffLine {
                        kind: DiffKind::Hunk,
                        old_no: None,
                        new_no: None,
                        hunk: None,
                        spans: DiffParser::spans(&parse_path.0, DiffParser::HUNK),
                    });
                }
                continue;
            }
            if raw.starts_with("@@") {
                saw_hunk = true;
                if let Some((old, new)) = DiffParser::hunk_start(raw) {
                    old_no = old;
                    new_no = new;
                }
                lines.push(DiffLine {
                    kind: DiffKind::Hunk,
                    old_no: None,
                    new_no: None,
                    hunk: None,
                    spans: DiffParser::spans(raw, DiffParser::HUNK),
                });
                continue;
            }
            if !saw_hunk {
                continue;
            }
            if let Some(added) = raw.strip_prefix('+') {
                lines.push(DiffLine {
                    kind: DiffKind::Add,
                    old_no: None,
                    new_no: Some(new_no),
                    hunk: None,
                    spans: DiffParser::spans(added, DiffParser::ADD),
                });
                new_no = new_no.saturating_add(1);
            } else if let Some(removed) = raw.strip_prefix('-') {
                lines.push(DiffLine {
                    kind: DiffKind::Remove,
                    old_no: Some(old_no),
                    new_no: None,
                    hunk: None,
                    spans: DiffParser::spans(removed, DiffParser::REM),
                });
                old_no = old_no.saturating_add(1);
            } else {
                let text = raw.strip_prefix(' ').unwrap_or(raw);
                lines.push(DiffLine {
                    kind: DiffKind::Context,
                    old_no: Some(old_no),
                    new_no: Some(new_no),
                    hunk: None,
                    spans: DiffParser::spans(text, DiffParser::CTX),
                });
                old_no = old_no.saturating_add(1);
                new_no = new_no.saturating_add(1);
            }
        }
        lines
    }
}

pub struct HunkRange {
    pub old_start: u32,
    pub old_count: u32,
    pub new_start: u32,
    pub new_count: u32,
}

impl HunkRange {
    pub(crate) fn index_for(
        ranges: &[Self],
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
            .map(|index| index as u32)
    }

    fn range(value: &str) -> Option<(u32, u32)> {
        let mut parts = value.split(',');
        let start = parts.next()?.parse().ok()?;
        let count = parts
            .next()
            .map(|count| count.parse().unwrap_or(1))
            .unwrap_or(1);
        Some((start, count))
    }

    pub(crate) fn parse(line: &str) -> Option<Self> {
        let body = line.strip_prefix("@@ ")?;
        let (ranges, _) = body.split_once(" @@")?;
        let mut parts = ranges.split_whitespace();
        let (old_start, old_count) = Self::range(parts.next()?.strip_prefix('-')?)?;
        let (new_start, new_count) = Self::range(parts.next()?.strip_prefix('+')?)?;
        Some(Self {
            old_start,
            old_count,
            new_start,
            new_count,
        })
    }

    pub(crate) fn read_spool(file: tempfile::NamedTempFile) -> Result<Vec<Self>, GitError> {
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
            if let Some(range) = Self::parse(line.trim_end_matches(['\r', '\n'])) {
                ranges.push(range);
            }
            index += 1;
        }
        Ok(ranges)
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

pub struct HunkPatches {
    pub header: String,
    pub hunks: Vec<String>,
}

impl HunkPatches {
    pub fn parse(diff: &str) -> Self {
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

impl From<HunkPatches> for (String, Vec<String>) {
    fn from(value: HunkPatches) -> Self {
        (value.header, value.hunks)
    }
}

pub(crate) struct DiffHeaderPath(pub(crate) String);

impl DiffHeaderPath {
    pub(crate) fn format_segment(prefix: &str, display: &str) -> String {
        let full = format!("{prefix}{display}");
        let needs_quote = full
            .bytes()
            .any(|b| matches!(b, b'"' | b'\\' | b'\n' | b'\r' | b'\t') || b < 0x20 || b == 0x7f);
        if !needs_quote {
            return full;
        }
        let mut out = String::with_capacity(full.len() + 2);
        out.push('"');
        for ch in full.chars() {
            match ch {
                '\\' => out.push_str("\\\\"),
                '"' => out.push_str("\\\""),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if (c as u32) < 0x20 || c == '\x7f' => {
                    out.push_str(&format!("\\{:03o}", c as u32));
                }
                c => out.push(c),
            }
        }
        out.push('"');
        out
    }

    fn find_trailing_quote_start(bytes: &[u8]) -> Option<usize> {
        if bytes.len() < 2 || *bytes.last()? != b'"' {
            return None;
        }
        let mut i = bytes.len() - 1;
        while i > 0 {
            i -= 1;
            if bytes[i] == b'"' {
                let mut backslashes = 0usize;
                let mut k = i;
                while k > 0 && bytes[k - 1] == b'\\' {
                    backslashes += 1;
                    k -= 1;
                }
                if backslashes.is_multiple_of(2) {
                    return Some(i);
                }
            }
        }
        None
    }
}

struct CQuotedSegment {
    text: String,
    next_pos: usize,
}

impl TryFrom<(&[u8], usize)> for CQuotedSegment {
    type Error = ();

    fn try_from((bytes, start): (&[u8], usize)) -> Result<Self, Self::Error> {
        if bytes.get(start) != Some(&b'"') {
            return Err(());
        }
        let mut pos = start + 1;
        let mut out = Vec::new();
        while pos < bytes.len() && bytes[pos] != b'"' {
            if bytes[pos] == b'\\' && pos + 1 < bytes.len() {
                pos += 1;
                match bytes[pos] {
                    b'n' => out.push(b'\n'),
                    b'r' => out.push(b'\r'),
                    b't' => out.push(b'\t'),
                    b'\\' => out.push(b'\\'),
                    b'"' => out.push(b'"'),
                    d @ b'0'..=b'7' => {
                        let mut val = u32::from(d - b'0');
                        for _ in 0..2 {
                            if pos + 1 < bytes.len() && matches!(bytes[pos + 1], b'0'..=b'7') {
                                pos += 1;
                                val = (val << 3) | u32::from(bytes[pos] - b'0');
                            }
                        }
                        out.push(val as u8);
                    }
                    other => out.push(other),
                }
            } else {
                out.push(bytes[pos]);
            }
            pos += 1;
        }
        if pos < bytes.len() && bytes[pos] == b'"' {
            pos += 1;
        }
        Ok(Self {
            text: String::from_utf8_lossy(&out).into_owned(),
            next_pos: pos,
        })
    }
}

impl TryFrom<&str> for DiffHeaderPath {
    type Error = ();

    fn try_from(raw: &str) -> Result<Self, Self::Error> {
        let rest = raw.strip_prefix("diff --git ").ok_or(())?;
        let bytes = rest.as_bytes();
        if rest.starts_with('"') {
            let mut pos = CQuotedSegment::try_from((bytes, 0))?.next_pos;
            if bytes.get(pos) != Some(&b' ') {
                return Err(());
            }
            pos += 1;
            let second = if bytes.get(pos) == Some(&b'"') {
                CQuotedSegment::try_from((bytes, pos))?.text
            } else {
                rest.get(pos..).ok_or(())?.to_string()
            };
            let path = second.strip_prefix("b/").unwrap_or(&second);
            return Ok(Self(path.to_string()));
        }
        if rest.ends_with('"') {
            let start = Self::find_trailing_quote_start(bytes).ok_or(())?;
            let second = CQuotedSegment::try_from((bytes, start))?.text;
            let path = second.strip_prefix("b/").unwrap_or(&second);
            return Ok(Self(path.to_string()));
        }
        if rest.len() > 1 && (rest.len() - 1).is_multiple_of(2) {
            let mid = (rest.len() - 1) / 2;
            if let Some((left, right)) = rest.split_at_checked(mid)
                && let Some(right) = right.strip_prefix(' ')
                && let Some(a_path) = left.strip_prefix("a/")
                && let Some(b_path) = right.strip_prefix("b/")
                && a_path == b_path
            {
                return Ok(Self(b_path.to_string()));
            }
        }
        let (_, b_path) = rest.rsplit_once(" b/").ok_or(())?;
        Ok(Self(b_path.to_string()))
    }
}

#[cfg(test)]
mod diff_tests {
    use super::*;

    const DIFF: &str = "diff --git a/f.rs b/f.rs\nindex 1..2 100644\n--- a/f.rs\n+++ b/f.rs\n@@ -1,3 +1,3 @@\n fn main() {\n-    let x = 1;\n+    let x = 2;\n }\n";

    #[test]
    fn skips_file_headers() {
        let lines = DiffParser::parse(DIFF);
        assert!(
            !lines
                .iter()
                .any(|l| l.spans[0].text.starts_with("diff --git"))
        );
        assert!(!lines.iter().any(|l| l.spans[0].text.starts_with("+++")));
    }

    #[test]
    fn classifies_kinds_and_numbers() {
        let lines = DiffParser::parse(DIFF);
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
        assert!(DiffParser::parse("").is_empty());
    }

    #[test]
    fn separates_multiple_files_without_rendering_git_headers_as_code() {
        let diff = format!("{DIFF}{}", DIFF.replace("f.rs", "g.rs"));
        let lines = DiffParser::parse(&diff);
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
        let lines = DiffParser::parse_review(DIFF);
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
        let (total, win) = DiffParser::window(&lines(10), 2, 3);
        assert_eq!(total, 10);
        assert_eq!(win.len(), 3);
        assert_eq!(win[0].old_no, Some(2));
    }

    #[test]
    fn clamps_at_bottom() {
        let (total, win) = DiffParser::window(&lines(10), 8, 5);
        assert_eq!(total, 10);
        assert_eq!(win.len(), 2);
    }

    #[test]
    fn top_past_end_is_empty() {
        let (_, win) = DiffParser::window(&lines(3), 99, 5);
        assert!(win.is_empty());
    }

    #[test]
    fn empty_input() {
        let (total, win) = DiffParser::window(&[], 0, 5);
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
