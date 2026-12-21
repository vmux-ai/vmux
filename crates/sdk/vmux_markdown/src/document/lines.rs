use super::BlockAnchor;

pub(super) struct SourceLines<'a> {
    source: &'a str,
    starts: Vec<usize>,
}

impl<'a> SourceLines<'a> {
    pub(super) fn new(source: &'a str) -> Self {
        let mut starts = vec![0];
        for (index, byte) in source.bytes().enumerate() {
            if byte == b'\n' {
                starts.push(index + 1);
            }
        }
        Self { source, starts }
    }

    pub(super) fn source(&self) -> &'a str {
        self.source
    }

    pub(super) fn offset_to_line(&self, byte: usize) -> u32 {
        match self.starts.binary_search(&byte) {
            Ok(index) => index as u32,
            Err(index) => index.saturating_sub(1) as u32,
        }
    }

    pub(super) fn line_bounds(&self, line: u32) -> (usize, usize) {
        let idx = line as usize;
        let start = self.starts.get(idx).copied().unwrap_or(0);
        let end = self
            .starts
            .get(idx + 1)
            .copied()
            .unwrap_or(self.source.len());
        (start, end)
    }

    pub(super) fn line_text(&self, line: u32) -> &'a str {
        let (start, end) = self.line_bounds(line);
        let slice = self.source.get(start..end).unwrap_or("");
        slice.trim_end_matches(['\r', '\n'])
    }
}

pub(super) struct AnchorCandidate {
    pub(super) start: usize,
    pub(super) end: usize,
}

impl AnchorCandidate {
    pub(super) fn extract(self, lines: &SourceLines<'_>, anchors: &mut Vec<BlockAnchor>) {
        let source = lines.source();
        if self.start >= self.end || self.end > source.len() {
            return;
        }
        let line = lines.offset_to_line(self.end.saturating_sub(1));
        let (line_start, line_end) = lines.line_bounds(line);
        let line_slice = source
            .get(line_start..line_end)
            .unwrap_or_default()
            .trim_end_matches(['\r', '\n']);
        let line_trimmed_end = line_start + line_slice.trim_end().len();
        if self.end < line_trimmed_end {
            return;
        }
        let text_end = self.end.min(line_trimmed_end);
        let seg_start = self.start.max(line_start);
        if seg_start >= text_end {
            return;
        }
        let Some(segment) = source.get(seg_start..text_end) else {
            return;
        };
        let Some((before, candidate)) = segment.rsplit_once('^') else {
            return;
        };
        if candidate.is_empty()
            || !candidate.chars().all(|character| {
                character.is_ascii_alphanumeric() || matches!(character, '-' | '_')
            })
        {
            return;
        }
        let caret_pos = seg_start + before.len();
        let preceded_by_space = source
            .get(line_start..caret_pos)
            .unwrap_or_default()
            .chars()
            .next_back()
            .is_some_and(char::is_whitespace);
        if !preceded_by_space {
            return;
        }
        if anchors
            .iter()
            .any(|anchor| anchor.line == line && anchor.id.eq_ignore_ascii_case(candidate))
        {
            return;
        }
        anchors.push(BlockAnchor {
            id: candidate.to_string(),
            line,
            start: caret_pos,
            end: text_end,
        });
    }
}
