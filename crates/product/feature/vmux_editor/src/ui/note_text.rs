use vmux_api::editor::SelSpan;
use vmux_markdown::InlineSource;
pub(super) use vmux_markdown::{
    InlineSpanKind as NoteInlineKind, InlineSpanNode as NoteInlineNode,
};

use crate::text::{CellCharIndex, CharCells};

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
            cells += CharCells::from(character).0;
        }
        (line, cells)
    }
}

#[derive(Clone, Copy)]
pub(super) struct NoteRenderedPosition<'a>(pub(super) &'a str, pub(super) u32, pub(super) u32);

impl From<NoteRenderedPosition<'_>> for (u32, u32) {
    fn from(query: NoteRenderedPosition<'_>) -> Self {
        let offset = u32::from(InlineSource {
            source: query.0,
            heading_level: None,
            target: query.2,
        });
        NoteCellPosition(query.0, query.1, offset).into()
    }
}

#[derive(Clone, Copy)]
pub(super) struct NoteCharOffset(pub(super) u32);

impl From<(&str, u32, u32, u32)> for NoteCharOffset {
    fn from((source, start_line, line, col): (&str, u32, u32, u32)) -> Self {
        let target = line.saturating_sub(start_line) as usize;
        let lines = source.split('\n').collect::<Vec<_>>();
        let before = lines
            .iter()
            .take(target.min(lines.len()))
            .map(|line| line.chars().count() as u32 + 1)
            .sum::<u32>();
        let length = lines
            .get(target)
            .map_or(0, |line| line.chars().count() as u32);
        Self(before + col.min(length))
    }
}

pub(super) struct NoteSelectionRanges(pub(super) Vec<(u32, u32)>);

impl From<(&str, u32, &[SelSpan])> for NoteSelectionRanges {
    fn from((source, start_line, selections): (&str, u32, &[SelSpan])) -> Self {
        let lines = source.split('\n').collect::<Vec<_>>();
        let mut ranges = Vec::new();
        for selection in selections {
            if selection.line < start_line || (selection.line - start_line) as usize >= lines.len()
            {
                continue;
            }
            let line_text = lines[(selection.line - start_line) as usize];
            let start_col = CellCharIndex::from((line_text, selection.start)).0 as u32;
            let start = NoteCharOffset::from((source, start_line, selection.line, start_col)).0;
            let end_col = if selection.end == u32::MAX {
                line_text.chars().count() as u32
            } else {
                CellCharIndex::from((line_text, selection.end)).0 as u32
            };
            let end = NoteCharOffset::from((source, start_line, selection.line, end_col)).0;
            let (low, high) = (start.min(end), start.max(end));
            if low < high {
                ranges.push((low, high));
            }
        }
        Self(ranges)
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

    fn live_preview(source: &str, caret: u32) -> String {
        let chars = source.chars().collect::<Vec<_>>();
        let nodes = Vec::<NoteInlineNode>::from(InlineSource {
            source,
            ..Default::default()
        });
        let mut output = String::new();
        append_live_nodes(&chars, &nodes, caret, &mut output);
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
                    output.extend(
                        source[*start as usize..*end as usize]
                            .iter()
                            .map(|character| match *character == '\n' {
                                true => ' ',
                                false => *character,
                            }),
                    );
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
                    append_live_nodes(source, children, caret, output);
                    if reveal {
                        output.extend(source[*suffix_start as usize..*end as usize].iter());
                    }
                }
            }
        }
    }

    #[test]
    fn list_prefix_excludes_marker_and_task_checkbox() {
        let list_prefix = |source| {
            Option::<(usize, usize)>::from(InlineSource {
                source,
                ..Default::default()
            })
        };
        assert_eq!(list_prefix("- item"), Some((0, 2)));
        assert_eq!(list_prefix("  12. item"), Some((2, 6)));
        assert_eq!(list_prefix("- [ ] task"), Some((0, 6)));
        assert_eq!(list_prefix("  * [x] done"), Some((2, 8)));
        assert_eq!(list_prefix("paragraph"), None);
    }

    #[test]
    fn live_preview_preserves_paragraph_flow() {
        let source = "first line\nsecond line\nthird line";
        assert_eq!(live_preview(source, 4), "first line second line third line");
        assert_eq!(NoteCharOffset::from((source, 5, 7, 3)).0, 26);
        assert_eq!(<(u32, u32)>::from(NoteCellPosition(source, 5, 26)), (7, 3));
    }

    #[test]
    fn live_preview_reveals_only_active_inline_syntax() {
        let source = "plain `code` and **bold** with [link](https://vmux.ai)";
        assert_eq!(live_preview(source, 2), "plain code and bold with link");
        assert_eq!(live_preview(source, 8), "plain `code` and bold with link");
        assert_eq!(
            live_preview(source, 20),
            "plain code and **bold** with link"
        );
        assert_eq!(
            live_preview(source, 35),
            "plain code and bold with [link](https://vmux.ai)"
        );
    }

    #[test]
    fn live_preview_uses_wiki_link_label() {
        let source = "See [[projects/vmux|vmux project]] now";
        assert_eq!(live_preview(source, 1), "See vmux project now");
        assert_eq!(
            live_preview(source, 10),
            "See [[projects/vmux|vmux project]] now"
        );
    }
}
