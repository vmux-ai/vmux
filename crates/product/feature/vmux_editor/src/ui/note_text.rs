use vmux_api::editor::SelSpan;
use vmux_markdown::InlineSource;
pub(super) use vmux_markdown::{
    InlineSpanKind as NoteInlineKind, InlineSpanNode as NoteInlineNode,
};

use crate::text::DisplayCells;

#[derive(Clone, Copy)]
pub(super) struct NoteCellPosition<'a>(pub(super) &'a str, pub(super) u32, pub(super) u32);

impl From<NoteCellPosition<'_>> for (u32, u32) {
    fn from(query: NoteCellPosition<'_>) -> Self {
        let mut line = query.1;
        let mut column = 0;
        for character in query.0.chars().take(query.2 as usize) {
            if character == '\n' {
                line = line.saturating_add(1);
                column = 0;
            } else {
                column += 1;
            }
        }
        let text = query
            .0
            .lines()
            .nth(line.saturating_sub(query.1) as usize)
            .unwrap_or_default();
        let mut cells = 0;
        for character in text.chars().take(column as usize) {
            cells += DisplayCells::width_of(character);
        }
        (line, cells)
    }
}

#[derive(Clone, Copy)]
pub(super) struct NoteRenderedPosition<'a>(pub(super) &'a str, pub(super) u32, pub(super) u32);

impl From<NoteRenderedPosition<'_>> for (u32, u32) {
    fn from(query: NoteRenderedPosition<'_>) -> Self {
        let offset = InlineSource::new(query.0).rendered_char_offset(query.2);
        NoteCellPosition(query.0, query.1, offset).into()
    }
}

#[derive(Clone, Copy)]
pub(super) struct NoteText<'a> {
    source: &'a str,
}

impl<'a> NoteText<'a> {
    pub(super) fn new(source: &'a str) -> Self {
        Self { source }
    }

    pub(super) fn list_marker_prefix_len(line: &str) -> Option<(usize, usize)> {
        InlineSource::list_marker_prefix_len(line)
    }

    pub(super) fn inline_nodes(self, heading_level: Option<u8>) -> Vec<NoteInlineNode> {
        InlineSource::new(self.source).parse_nodes(heading_level)
    }

    pub(super) fn offset(self, start_line: u32, line: u32, col: u32) -> u32 {
        let target = line.saturating_sub(start_line) as usize;
        let lines = self.source.split('\n').collect::<Vec<_>>();
        let before = lines
            .iter()
            .take(target.min(lines.len()))
            .map(|line| line.chars().count() as u32 + 1)
            .sum::<u32>();
        let length = lines
            .get(target)
            .map_or(0, |line| line.chars().count() as u32);
        before + col.min(length)
    }

    pub(super) fn selection_ranges(
        self,
        start_line: u32,
        selections: &[SelSpan],
    ) -> Vec<(u32, u32)> {
        let lines = self.source.split('\n').collect::<Vec<_>>();
        let mut ranges = Vec::new();
        for selection in selections {
            if selection.line < start_line || (selection.line - start_line) as usize >= lines.len()
            {
                continue;
            }
            let line_text = lines[(selection.line - start_line) as usize];
            let cells = DisplayCells::from(line_text);
            let start_col = cells.char_at(selection.start) as u32;
            let start = self.offset(start_line, selection.line, start_col);
            let end_col = if selection.end == u32::MAX {
                line_text.chars().count() as u32
            } else {
                cells.char_at(selection.end) as u32
            };
            let end = self.offset(start_line, selection.line, end_col);
            let (low, high) = (start.min(end), start.max(end));
            if low < high {
                ranges.push((low, high));
            }
        }
        ranges
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rendered_pointer_skips_hidden_markdown_and_uses_display_cells() {
        assert_eq!(
            <(u32, u32)>::from(NoteRenderedPosition("日本 `code` end", 3, 8)),
            (3, 12)
        );
        assert_eq!(
            <(u32, u32)>::from(NoteRenderedPosition("## Heading", 7, 4)),
            (7, 7)
        );
        assert_eq!(
            <(u32, u32)>::from(NoteRenderedPosition("a **bold** end", 0, 7)),
            (0, 11)
        );
    }

    #[test]
    fn rendered_pointer_tracks_fenced_code_lines_without_counting_fences() {
        let source = "```rust\nlet n = 1;\nlet m = 2;\n```";
        assert_eq!(
            <(u32, u32)>::from(NoteRenderedPosition(source, 4, 14)),
            (6, 4)
        );
    }

    impl<'a> NoteText<'a> {
        fn live_preview(source: &'a str, caret: u32) -> String {
            let chars = source.chars().collect::<Vec<_>>();
            let nodes = Self::new(source).inline_nodes(None);
            let mut output = String::new();
            Self::append_live_nodes(&chars, &nodes, caret, &mut output);
            output
        }

        fn append_live_nodes(
            source: &[char],
            nodes: &[NoteInlineNode],
            caret: u32,
            output: &mut String,
        ) {
            for node in nodes {
                match node {
                    NoteInlineNode::Text { start, end } => {
                        output.extend(source[*start as usize..*end as usize].iter().map(
                            |character| match *character == '\n' {
                                true => ' ',
                                false => *character,
                            },
                        ));
                    }
                    NoteInlineNode::Syntax {
                        start,
                        prefix_end,
                        suffix_start,
                        end,
                        children,
                        ..
                    } => {
                        let reveal = *start <= caret && caret <= *end;
                        if reveal {
                            output.extend(source[*start as usize..*prefix_end as usize].iter());
                        }
                        Self::append_live_nodes(source, children, caret, output);
                        if reveal {
                            output.extend(source[*suffix_start as usize..*end as usize].iter());
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn list_prefix_excludes_marker_and_task_checkbox() {
        assert_eq!(NoteText::list_marker_prefix_len("- item"), Some((0, 2)));
        assert_eq!(NoteText::list_marker_prefix_len("  12. item"), Some((2, 6)));
        assert_eq!(NoteText::list_marker_prefix_len("- [ ] task"), Some((0, 6)));
        assert_eq!(
            NoteText::list_marker_prefix_len("  * [x] done"),
            Some((2, 8))
        );
        assert_eq!(NoteText::list_marker_prefix_len("paragraph"), None);
    }

    #[test]
    fn live_preview_preserves_paragraph_flow() {
        let source = "first line\nsecond line\nthird line";
        let text = NoteText::new(source);
        assert_eq!(
            NoteText::live_preview(source, 4),
            "first line second line third line"
        );
        assert_eq!(text.offset(5, 7, 3), 26);
        assert_eq!(<(u32, u32)>::from(NoteCellPosition(source, 5, 26)), (7, 3));
    }

    #[test]
    fn live_preview_reveals_only_active_inline_syntax() {
        let source = "plain `code` and **bold** with [link](https://vmux.ai)";
        assert_eq!(
            NoteText::live_preview(source, 2),
            "plain code and bold with link"
        );
        assert_eq!(
            NoteText::live_preview(source, 8),
            "plain `code` and bold with link"
        );
        assert_eq!(
            NoteText::live_preview(source, 20),
            "plain code and **bold** with link"
        );
        assert_eq!(
            NoteText::live_preview(source, 35),
            "plain code and bold with [link](https://vmux.ai)"
        );
    }

    #[test]
    fn live_preview_uses_wiki_link_label() {
        let source = "See [[projects/vmux|vmux project]] now";
        assert_eq!(NoteText::live_preview(source, 1), "See vmux project now");
        assert_eq!(
            NoteText::live_preview(source, 10),
            "See [[projects/vmux|vmux project]] now"
        );
    }
}
