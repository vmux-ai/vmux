use similar::{ChangeTag, TextDiff};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChangeKind {
    Equal,
    Delete,
    Insert,
}

impl From<ChangeTag> for ChangeKind {
    fn from(tag: ChangeTag) -> Self {
        match tag {
            ChangeTag::Equal => Self::Equal,
            ChangeTag::Delete => Self::Delete,
            ChangeTag::Insert => Self::Insert,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct DiffStats {
    pub added: u32,
    pub removed: u32,
}

impl DiffStats {
    pub fn compute(old: &str, new: &str) -> Self {
        let mut stats = Self::default();
        for change in TextDiff::from_lines(old, new).iter_all_changes() {
            match change.tag() {
                ChangeTag::Insert => stats.added = stats.added.saturating_add(1),
                ChangeTag::Delete => stats.removed = stats.removed.saturating_add(1),
                ChangeTag::Equal => {}
            }
        }
        stats
    }

    pub fn is_empty(&self) -> bool {
        self.added == 0 && self.removed == 0
    }

    pub fn total(&self) -> u32 {
        self.added.saturating_add(self.removed)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineChange {
    pub kind: ChangeKind,
    pub old_line: Option<u32>,
    pub new_line: Option<u32>,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LineDiff {
    pub lines: Vec<LineChange>,
    pub stats: DiffStats,
}

impl LineDiff {
    pub fn compute(old: &str, new: &str) -> Self {
        let mut lines = Vec::new();
        let mut stats = DiffStats::default();
        for change in TextDiff::from_lines(old, new).iter_all_changes() {
            let kind = ChangeKind::from(change.tag());
            match kind {
                ChangeKind::Insert => stats.added = stats.added.saturating_add(1),
                ChangeKind::Delete => stats.removed = stats.removed.saturating_add(1),
                ChangeKind::Equal => {}
            }
            lines.push(LineChange {
                kind,
                old_line: change
                    .old_index()
                    .map(|idx| u32::try_from(idx.saturating_add(1)).unwrap_or(u32::MAX)),
                new_line: change
                    .new_index()
                    .map(|idx| u32::try_from(idx.saturating_add(1)).unwrap_or(u32::MAX)),
                text: change.value().trim_end_matches('\n').to_string(),
            });
        }
        Self { lines, stats }
    }

    pub fn changed(old: &str, new: &str) -> Vec<LineChange> {
        Self::compute(old, new)
            .lines
            .into_iter()
            .filter(|line| line.kind != ChangeKind::Equal)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_line_changes_and_stats() {
        let diff = LineDiff::compute("a\nb\nc\n", "a\nx\nc\nd\n");
        assert_eq!(
            diff.stats,
            DiffStats {
                added: 2,
                removed: 1
            }
        );
        assert_eq!(diff.stats.total(), 3);
        assert!(!diff.stats.is_empty());
        assert_eq!(diff.lines.len(), 5);
        assert_eq!(diff.lines[0].kind, ChangeKind::Equal);
        assert_eq!(diff.lines[0].old_line, Some(1));
        assert_eq!(diff.lines[0].new_line, Some(1));
        assert_eq!(diff.lines[1].kind, ChangeKind::Delete);
        assert_eq!(diff.lines[1].text, "b");
        assert_eq!(diff.lines[2].kind, ChangeKind::Insert);
        assert_eq!(diff.lines[2].text, "x");
    }

    #[test]
    fn changed_filters_equal_lines() {
        let changed = LineDiff::changed("keep\nold\n", "keep\nnew\n");
        assert_eq!(changed.len(), 2);
        assert_eq!(changed[0].kind, ChangeKind::Delete);
        assert_eq!(changed[0].text, "old");
        assert_eq!(changed[1].kind, ChangeKind::Insert);
        assert_eq!(changed[1].text, "new");
    }

    #[test]
    fn identical_inputs_report_empty_stats() {
        let stats = DiffStats::compute("same\n", "same\n");
        assert!(stats.is_empty());
        assert_eq!(stats.total(), 0);
    }
}
