use similar::TextDiff;

use crate::line::{ChangeKind, LineChange};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HunkRange {
    pub old_start: u32,
    pub old_count: u32,
    pub new_start: u32,
    pub new_count: u32,
}

impl HunkRange {
    pub fn parse(line: &str) -> Option<Self> {
        let body = line.strip_prefix("@@ ")?;
        let (ranges, _) = body.split_once(" @@")?;
        let mut parts = ranges.split_whitespace();
        let (old_start, old_count) = Self::parse_span(parts.next()?.strip_prefix('-')?)?;
        let (new_start, new_count) = Self::parse_span(parts.next()?.strip_prefix('+')?)?;
        Some(Self {
            old_start,
            old_count,
            new_start,
            new_count,
        })
    }

    pub fn contains_old(&self, line: u32) -> bool {
        line >= self.old_start && line < self.old_start.saturating_add(self.old_count)
    }

    pub fn contains_new(&self, line: u32) -> bool {
        line >= self.new_start && line < self.new_start.saturating_add(self.new_count)
    }

    pub fn format_header(&self) -> String {
        format!(
            "@@ -{},{} +{},{} @@",
            self.old_start, self.old_count, self.new_start, self.new_count
        )
    }

    fn parse_span(value: &str) -> Option<(u32, u32)> {
        let mut parts = value.split(',');
        let start = parts.next()?.parse().ok()?;
        let count = parts
            .next()
            .map(|count| count.parse().unwrap_or(1))
            .unwrap_or(1);
        Some((start, count))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffHunk {
    pub range: HunkRange,
    pub lines: Vec<LineChange>,
}

impl DiffHunk {
    pub fn compute(old: &str, new: &str, context_radius: usize) -> Vec<Self> {
        let diff = TextDiff::from_lines(old, new);
        let mut hunks = Vec::new();
        for group in diff.grouped_ops(context_radius) {
            let (Some(first), Some(last)) = (group.first(), group.last()) else {
                continue;
            };
            let old_span = first.old_range().start..last.old_range().end;
            let new_span = first.new_range().start..last.new_range().end;
            let old_count = u32::try_from(old_span.len()).unwrap_or(u32::MAX);
            let new_count = u32::try_from(new_span.len()).unwrap_or(u32::MAX);
            let old_start = if old_count == 0 {
                u32::try_from(old_span.start).unwrap_or(u32::MAX)
            } else {
                u32::try_from(old_span.start.saturating_add(1)).unwrap_or(u32::MAX)
            };
            let new_start = if new_count == 0 {
                u32::try_from(new_span.start).unwrap_or(u32::MAX)
            } else {
                u32::try_from(new_span.start.saturating_add(1)).unwrap_or(u32::MAX)
            };
            let mut lines = Vec::new();
            for op in &group {
                for change in diff.iter_changes(op) {
                    lines.push(LineChange {
                        kind: ChangeKind::from(change.tag()),
                        old_line: change
                            .old_index()
                            .map(|idx| u32::try_from(idx.saturating_add(1)).unwrap_or(u32::MAX)),
                        new_line: change
                            .new_index()
                            .map(|idx| u32::try_from(idx.saturating_add(1)).unwrap_or(u32::MAX)),
                        text: change.value().trim_end_matches('\n').to_string(),
                    });
                }
            }
            hunks.push(Self {
                range: HunkRange {
                    old_start,
                    old_count,
                    new_start,
                    new_count,
                },
                lines,
            });
        }
        hunks
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_formats_hunk_headers() {
        let parsed = HunkRange::parse("@@ -10,4 +12,6 @@ fn demo()").expect("valid hunk");
        assert_eq!(
            parsed,
            HunkRange {
                old_start: 10,
                old_count: 4,
                new_start: 12,
                new_count: 6,
            }
        );
        assert!(parsed.contains_old(10));
        assert!(parsed.contains_old(13));
        assert!(!parsed.contains_old(14));
        assert!(parsed.contains_new(17));
        assert!(!parsed.contains_new(18));
        assert_eq!(parsed.format_header(), "@@ -10,4 +12,6 @@");

        let single = HunkRange::parse("@@ -1 +1 @@").expect("implicit single-line count");
        assert_eq!(single.old_count, 1);
        assert_eq!(single.new_count, 1);
    }

    #[test]
    fn groups_hunks_with_requested_context_radius() {
        let old = "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n";
        let new = "1\n2b\n3\n4\n5\n6\n7\n8\n9b\n10\n";
        let hunks = DiffHunk::compute(old, new, 1);
        assert_eq!(hunks.len(), 2);
        assert_eq!(
            hunks[0].range,
            HunkRange {
                old_start: 1,
                old_count: 3,
                new_start: 1,
                new_count: 3,
            }
        );
        assert_eq!(
            hunks[1].range,
            HunkRange {
                old_start: 8,
                old_count: 3,
                new_start: 8,
                new_count: 3,
            }
        );
    }
}
