use similar::{DiffOp, TextDiff};

use crate::line::Stats;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SideBySideKind {
    Context,
    Added,
    Removed,
    Modified,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SideBySideRow {
    pub kind: SideBySideKind,
    pub left_line: Option<u32>,
    pub left_text: String,
    pub right_line: Option<u32>,
    pub right_text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SideBySideDiff {
    pub rows: Vec<SideBySideRow>,
    pub stats: Stats,
}

impl From<(&str, &str)> for SideBySideDiff {
    fn from((old, new): (&str, &str)) -> Self {
        let old_lines: Vec<&str> = old.lines().collect();
        let new_lines: Vec<&str> = new.lines().collect();
        Self::from((old_lines.as_slice(), new_lines.as_slice(), 0))
    }
}

impl From<(&[&str], &[&str], u32)> for SideBySideDiff {
    fn from((old, new, base_line): (&[&str], &[&str], u32)) -> Self {
        let diff = TextDiff::from_slices(old, new);
        let mut rows = Vec::new();
        let mut stats = Stats::default();
        let line_no = |index: usize| {
            base_line
                .saturating_add(u32::try_from(index).unwrap_or(u32::MAX))
                .saturating_add(1)
        };
        for op in diff.ops() {
            let (old_range, new_range) = (op.old_range(), op.new_range());
            if matches!(op, DiffOp::Equal { .. }) {
                for offset in 0..old_range.len() {
                    let oi = old_range.start.saturating_add(offset);
                    let nj = new_range.start.saturating_add(offset);
                    rows.push(SideBySideRow {
                        kind: SideBySideKind::Context,
                        left_line: Some(line_no(oi)),
                        left_text: old.get(oi).copied().unwrap_or_default().to_string(),
                        right_line: Some(line_no(nj)),
                        right_text: new.get(nj).copied().unwrap_or_default().to_string(),
                    });
                }
                continue;
            }
            stats.removed = stats
                .removed
                .saturating_add(u32::try_from(old_range.len()).unwrap_or(u32::MAX));
            stats.added = stats
                .added
                .saturating_add(u32::try_from(new_range.len()).unwrap_or(u32::MAX));
            for offset in 0..old_range.len().max(new_range.len()) {
                let left =
                    (offset < old_range.len()).then(|| old_range.start.saturating_add(offset));
                let right =
                    (offset < new_range.len()).then(|| new_range.start.saturating_add(offset));
                let kind = match (left, right) {
                    (Some(_), Some(_)) => SideBySideKind::Modified,
                    (Some(_), None) => SideBySideKind::Removed,
                    (None, Some(_)) => SideBySideKind::Added,
                    (None, None) => continue,
                };
                rows.push(SideBySideRow {
                    kind,
                    left_line: left.map(line_no),
                    left_text: left
                        .and_then(|oi| old.get(oi).copied())
                        .unwrap_or_default()
                        .to_string(),
                    right_line: right.map(line_no),
                    right_text: right
                        .and_then(|nj| new.get(nj).copied())
                        .unwrap_or_default()
                        .to_string(),
                });
            }
        }
        Self { rows, stats }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aligns_modified_added_and_removed_lines_side_by_side() {
        let old = ["status: Applied", "- Study algorithms", "- Review notes"];
        let new = [
            "status: Interview",
            "- Study algorithms",
            "- Practice system design",
            "- Prepare questions",
        ];
        let diff = SideBySideDiff::from((old.as_slice(), new.as_slice(), 2));
        assert_eq!(diff.stats.removed, 2);
        assert_eq!(diff.stats.added, 3);
        assert!(diff.rows.iter().any(|row| {
            row.kind == SideBySideKind::Modified
                && row.left_line == Some(3)
                && row.left_text == "status: Applied"
                && row.right_line == Some(3)
                && row.right_text == "status: Interview"
        }));
        assert!(diff.rows.iter().any(|row| {
            row.kind == SideBySideKind::Added
                && row.left_line.is_none()
                && row.right_text == "- Prepare questions"
        }));
    }

    #[test]
    fn identical_inputs_report_no_changes() {
        let diff = SideBySideDiff::from(("# Notes\nAll caught up.\n", "# Notes\nAll caught up."));
        assert_eq!(
            diff.stats,
            Stats {
                added: 0,
                removed: 0
            }
        );
        assert_eq!(diff.rows.len(), 2);
        assert!(
            diff.rows
                .iter()
                .all(|row| row.kind == SideBySideKind::Context)
        );
    }
}
