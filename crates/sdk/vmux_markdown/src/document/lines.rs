use std::ops::Index;

use super::BlockAnchor;

pub(super) struct SourceLines<'a> {
    pub(super) source: &'a str,
    pub(super) starts: Vec<usize>,
}

impl<'a> From<&'a str> for SourceLines<'a> {
    fn from(source: &'a str) -> Self {
        let mut starts = vec![0];
        for (index, byte) in source.bytes().enumerate() {
            if byte == b'\n' {
                starts.push(index + 1);
            }
        }
        Self { source, starts }
    }
}

impl Index<u32> for SourceLines<'_> {
    type Output = str;

    fn index(&self, line: u32) -> &Self::Output {
        let idx = line as usize;
        let start = self.starts.get(idx).copied().unwrap_or(0);
        let end = self
            .starts
            .get(idx + 1)
            .copied()
            .unwrap_or(self.source.len());
        self.source
            .get(start..end)
            .unwrap_or("")
            .trim_end_matches(['\r', '\n'])
    }
}

pub(super) struct AnchorCandidate {
    pub(super) start: usize,
    pub(super) end: usize,
}

impl TryFrom<(AnchorCandidate, &SourceLines<'_>)> for BlockAnchor {
    type Error = ();

    fn try_from((candidate, lines): (AnchorCandidate, &SourceLines<'_>)) -> Result<Self, ()> {
        let source = lines.source;
        if candidate.start >= candidate.end || candidate.end > source.len() {
            return Err(());
        }
        let end_byte = candidate.end.saturating_sub(1);
        let line = match lines.starts.binary_search(&end_byte) {
            Ok(index) => index as u32,
            Err(index) => index.saturating_sub(1) as u32,
        };
        let idx = line as usize;
        let line_start = lines.starts.get(idx).copied().unwrap_or(0);
        let line_end = lines.starts.get(idx + 1).copied().unwrap_or(source.len());
        let line_slice = source
            .get(line_start..line_end)
            .unwrap_or_default()
            .trim_end_matches(['\r', '\n']);
        let line_trimmed_end = line_start + line_slice.trim_end().len();
        if candidate.end < line_trimmed_end {
            return Err(());
        }
        let text_end = candidate.end.min(line_trimmed_end);
        let seg_start = candidate.start.max(line_start);
        if seg_start >= text_end {
            return Err(());
        }
        let segment = source.get(seg_start..text_end).ok_or(())?;
        let (before, id) = segment.rsplit_once('^').ok_or(())?;
        if id.is_empty()
            || !id.chars().all(|character| {
                character.is_ascii_alphanumeric() || matches!(character, '-' | '_')
            })
        {
            return Err(());
        }
        let caret_pos = seg_start + before.len();
        let preceded_by_space = source
            .get(line_start..caret_pos)
            .unwrap_or_default()
            .chars()
            .next_back()
            .is_some_and(char::is_whitespace);
        if !preceded_by_space {
            return Err(());
        }
        Ok(Self {
            id: id.to_string(),
            line,
            start: caret_pos,
            end: text_end,
        })
    }
}
