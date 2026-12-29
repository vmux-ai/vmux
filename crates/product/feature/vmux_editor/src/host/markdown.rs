use std::path::Path;

use vmux_api::knowledge::{KnowledgeProperty, KnowledgePropertyKind};
use vmux_contract::event::{
    NoteBlock, NoteBlockKind, NoteInline, NoteLinkTarget, NoteListItem, NoteTableAlign,
};
use vmux_markdown::{
    Block, FrontmatterMetadata, FrontmatterProperty, Inline, ListItem, Parser as MarkdownParser,
    PropertyKind, TableAlign,
};

use crate::host::highlight::Highlighter;

#[derive(Clone)]
pub(crate) struct ParsedNote {
    pub(crate) title: String,
    pub(crate) properties: Vec<KnowledgeProperty>,
    pub(crate) blocks: Vec<NoteBlock>,
}

struct MarkdownMetadata {
    title: String,
    properties: Vec<KnowledgeProperty>,
    title_line: Option<u32>,
    body_offset: usize,
}

impl MarkdownMetadata {
    fn from_frontmatter(frontmatter: FrontmatterMetadata) -> Self {
        let properties = frontmatter
            .properties
            .into_iter()
            .map(|property| MappedProperty::from(property).0)
            .collect();
        Self {
            title: frontmatter.title,
            properties,
            title_line: frontmatter.title_line,
            body_offset: frontmatter.body_offset,
        }
    }
}

struct MappedProperty(KnowledgeProperty);

impl From<FrontmatterProperty> for MappedProperty {
    fn from(property: FrontmatterProperty) -> Self {
        let kind = match property.kind {
            PropertyKind::Text => KnowledgePropertyKind::Text,
            PropertyKind::Number => KnowledgePropertyKind::Number,
            PropertyKind::Checkbox => KnowledgePropertyKind::Checkbox,
            PropertyKind::Date => KnowledgePropertyKind::Date,
            PropertyKind::List => KnowledgePropertyKind::List,
            PropertyKind::Link => KnowledgePropertyKind::Link,
            PropertyKind::Tags => KnowledgePropertyKind::Tags,
        };
        Self(KnowledgeProperty {
            key: property.key,
            kind,
            values: property.values,
        })
    }
}

pub(crate) struct FrontmatterPropertyPatch<'a>(
    pub(crate) &'a vmux_contract::event::FilePropertyEdit,
);

impl FrontmatterPropertyPatch<'_> {
    pub(crate) fn apply(&self, text: &str) -> Result<String, String> {
        let kind = match self.0.kind {
            KnowledgePropertyKind::Text => PropertyKind::Text,
            KnowledgePropertyKind::Number => PropertyKind::Number,
            KnowledgePropertyKind::Checkbox => PropertyKind::Checkbox,
            KnowledgePropertyKind::Date => PropertyKind::Date,
            KnowledgePropertyKind::List => PropertyKind::List,
            KnowledgePropertyKind::Link => PropertyKind::Link,
            KnowledgePropertyKind::Tags => PropertyKind::Tags,
        };
        vmux_markdown::FrontmatterEditor::from(text)
            .apply(&vmux_markdown::FrontmatterEdit {
                original_key: &self.0.original_key,
                key: &self.0.key,
                kind,
                values: &self.0.values,
                remove: self.0.remove,
            })
            .map_err(|error| error.to_string())
    }
}

impl ParsedNote {
    pub(crate) fn supports(path: &Path) -> bool {
        MarkdownParser::supports_path(path)
    }

    pub(crate) fn vertical_target(blocks: &[NoteBlock], line: u32, direction: i8) -> Option<u32> {
        let adjacent = if direction > 0 {
            line.saturating_add(1)
        } else {
            match line.checked_sub(1) {
                Some(line) => line,
                None => return Some(line),
            }
        };
        if blocks.iter().any(|block| {
            block.start_line <= adjacent && adjacent < Self::note_block_content_end(block)
        }) {
            return None;
        }
        if direction > 0 {
            blocks
                .iter()
                .find(|block| block.start_line > line)
                .map(|block| block.start_line)
                .or(Some(line))
        } else {
            blocks
                .iter()
                .rev()
                .find(|block| Self::note_block_content_end(block) <= line)
                .map(|block| Self::note_block_content_end(block).saturating_sub(1))
                .or(Some(line))
        }
    }

    #[cfg(test)]
    pub(crate) fn parse(text: &str) -> Self {
        Self::parse_with_scheme(text, true)
    }

    pub(crate) fn parse_with_scheme(text: &str, dark: bool) -> Self {
        let document = MarkdownParser::parse_document(text);
        let metadata = MarkdownMetadata::from_frontmatter(document.frontmatter);
        let mut blocks = Vec::with_capacity(document.blocks.len());
        for positioned in document.blocks {
            blocks.push(NoteBlock {
                start_line: positioned.start_line,
                end_line: positioned.end_line,
                source: positioned.source,
                block: Self::project_block(positioned.block, dark),
            });
        }
        if !metadata.title.is_empty()
            && !blocks
                .first()
                .is_some_and(|block| Self::heading_matches_title(&block.block, &metadata.title))
            && let Some(title_line) = metadata.title_line
        {
            let source = text.lines().nth(title_line as usize).unwrap_or("").into();
            blocks.insert(
                0,
                NoteBlock {
                    start_line: title_line,
                    end_line: title_line + 1,
                    source,
                    block: NoteBlockKind::Heading {
                        level: 1,
                        inlines: vec![NoteInline::Text(metadata.title.clone())],
                    },
                },
            );
        }
        if blocks.is_empty() {
            let body_line = Self::byte_to_line(text, metadata.body_offset);
            let source = text.get(metadata.body_offset..).unwrap_or("").to_string();
            let block = NoteBlockKind::Paragraph {
                inlines: Vec::new(),
            };
            blocks.push(NoteBlock {
                start_line: body_line,
                end_line: body_line + 1,
                source,
                block,
            });
        }
        Self {
            title: metadata.title,
            properties: metadata.properties,
            blocks,
        }
    }

    fn project_block(block: Block, dark: bool) -> NoteBlockKind {
        match block {
            Block::Heading { level, inlines } => NoteBlockKind::Heading {
                level,
                inlines: Self::project_inlines(inlines),
            },
            Block::Paragraph { inlines } => NoteBlockKind::Paragraph {
                inlines: Self::project_inlines(inlines),
            },
            Block::List {
                ordered,
                start,
                items,
            } => NoteBlockKind::List {
                ordered,
                start,
                items: Self::project_items(items, dark),
            },
            Block::CodeBlock(code) => {
                let token = code.lang.split_whitespace().next().unwrap_or_default();
                NoteBlockKind::CodeBlock {
                    lines: Highlighter::snippet(&code.code, token, dark),
                    lang: code.lang,
                }
            }
            Block::BlockQuote { blocks } => NoteBlockKind::BlockQuote {
                blocks: blocks
                    .into_iter()
                    .map(|child| Self::project_block(child, dark))
                    .collect(),
            },
            Block::Table {
                aligns,
                header,
                rows,
            } => NoteBlockKind::Table {
                aligns: aligns.into_iter().map(Self::project_align).collect(),
                header: header.into_iter().map(Self::project_inlines).collect(),
                rows: rows
                    .into_iter()
                    .map(|row| row.into_iter().map(Self::project_inlines).collect())
                    .collect(),
            },
            Block::ThematicBreak => NoteBlockKind::ThematicBreak,
            Block::Html { raw } => NoteBlockKind::Html { raw },
        }
    }

    fn project_items(items: Vec<ListItem>, dark: bool) -> Vec<NoteListItem> {
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            let mut blocks = Vec::with_capacity(item.blocks.len());
            for block in item.blocks {
                blocks.push(Self::project_block(block, dark));
            }
            out.push(NoteListItem {
                source_line: item.source_line,
                task: item.task,
                blocks,
            });
        }
        out
    }

    fn project_inlines(inlines: Vec<Inline>) -> Vec<NoteInline> {
        let mut out = Vec::with_capacity(inlines.len());
        for inline in inlines {
            let projected = match inline {
                Inline::Text(text) => NoteInline::Text(text),
                Inline::Code(code) => NoteInline::Code(code),
                Inline::Strong(children) => NoteInline::Strong(Self::project_inlines(children)),
                Inline::Emphasis(children) => NoteInline::Emph(Self::project_inlines(children)),
                Inline::Strikethrough(children) => {
                    NoteInline::Strike(Self::project_inlines(children))
                }
                Inline::Link { href, inlines } => NoteInline::Link {
                    href,
                    inlines: Self::project_inlines(inlines),
                    knowledge: None,
                },
                Inline::WikiLink {
                    target,
                    inlines,
                    embed,
                } => {
                    let mut children = Self::project_inlines(inlines);
                    if children.is_empty() && !target.is_empty() {
                        children.push(NoteInline::Text(target.clone()));
                    }
                    NoteInline::Link {
                        href: target.clone(),
                        inlines: children,
                        knowledge: Some(NoteLinkTarget {
                            target,
                            path: String::new(),
                            line: None,
                            exists: false,
                            embed,
                        }),
                    }
                }
                Inline::Image { src, alt } => NoteInline::Image { src, alt },
                Inline::SoftBreak => NoteInline::SoftBreak,
                Inline::HardBreak => NoteInline::HardBreak,
            };
            out.push(projected);
        }
        out
    }

    fn project_align(align: TableAlign) -> NoteTableAlign {
        match align {
            TableAlign::None => NoteTableAlign::None,
            TableAlign::Left => NoteTableAlign::Left,
            TableAlign::Center => NoteTableAlign::Center,
            TableAlign::Right => NoteTableAlign::Right,
        }
    }

    fn inline_text(inlines: &[NoteInline], output: &mut String) {
        for inline in inlines {
            match inline {
                NoteInline::Text(text) | NoteInline::Code(text) => output.push_str(text),
                NoteInline::Strong(children)
                | NoteInline::Emph(children)
                | NoteInline::Strike(children)
                | NoteInline::Link {
                    inlines: children, ..
                } => Self::inline_text(children, output),
                NoteInline::Image { alt, .. } => output.push_str(alt),
                NoteInline::SoftBreak | NoteInline::HardBreak => output.push(' '),
            }
        }
    }

    fn heading_matches_title(block: &NoteBlockKind, title: &str) -> bool {
        let NoteBlockKind::Heading { level: 1, inlines } = block else {
            return false;
        };
        let mut text = String::new();
        Self::inline_text(inlines, &mut text);
        text.trim() == title.trim()
    }

    fn byte_to_line(text: &str, offset: usize) -> u32 {
        let bytes = &text.as_bytes()[..offset.min(text.len())];
        bytes.iter().filter(|&&b| b == b'\n').count() as u32
    }

    fn note_block_content_end(block: &NoteBlock) -> u32 {
        if matches!(block.block, NoteBlockKind::CodeBlock { .. }) {
            return block.end_line;
        }
        let line_count = block
            .source
            .trim_end_matches(['\r', '\n'])
            .lines()
            .count()
            .max(1) as u32;
        block
            .start_line
            .saturating_add(line_count)
            .min(block.end_line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_paths() {
        assert!(ParsedNote::supports(Path::new("a.md")));
        assert!(ParsedNote::supports(Path::new("A.MARKDOWN")));
        assert!(ParsedNote::supports(Path::new("a.mdx")));
        assert!(!ParsedNote::supports(Path::new("a.rs")));
    }

    #[test]
    fn note_blocks_have_source_ranges() {
        let blocks = ParsedNote::parse("# Title\n\nParagraph\n\n- one\n- two\n").blocks;
        assert_eq!(blocks.len(), 3);
        assert_eq!((blocks[0].start_line, blocks[0].end_line), (0, 1));
        assert_eq!((blocks[1].start_line, blocks[1].end_line), (2, 3));
        assert_eq!((blocks[2].start_line, blocks[2].end_line), (4, 6));
    }

    #[test]
    fn blank_lines_separate_paragraphs() {
        let blocks = ParsedNote::parse("first\nline\n\nsecond\nline\n").blocks;
        assert_eq!(blocks.len(), 2);
        assert_eq!((blocks[0].start_line, blocks[0].end_line), (0, 2));
        assert_eq!((blocks[1].start_line, blocks[1].end_line), (3, 5));
        assert_eq!(ParsedNote::vertical_target(&blocks, 1, 1), Some(3));
        assert_eq!(ParsedNote::vertical_target(&blocks, 3, -1), Some(1));
        assert_eq!(ParsedNote::vertical_target(&blocks, 0, 1), None);
        assert_eq!(ParsedNote::vertical_target(&blocks, 4, -1), None);
        assert_eq!(ParsedNote::vertical_target(&blocks, 0, -1), Some(0));
        assert_eq!(ParsedNote::vertical_target(&blocks, 4, 1), Some(4));
    }

    #[test]
    fn blank_lines_inside_a_fenced_code_block_stay_editable() {
        let blocks = ParsedNote::parse("```text\none\n\ntwo\n```\n\nafter\n").blocks;
        assert_eq!(blocks.len(), 2);
        assert_eq!(ParsedNote::vertical_target(&blocks, 1, 1), None);
        assert_eq!(ParsedNote::vertical_target(&blocks, 3, -1), None);
    }

    #[test]
    fn a_paragraph_after_a_loose_list_item_tracks_the_list_content_end() {
        let blocks =
            ParsedNote::parse("- `vmux/` — references.\n\nThis structure is a starting point.\n")
                .blocks;
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].start_line, 0);
        assert_eq!(blocks[1].start_line, 2);
        assert_eq!(ParsedNote::vertical_target(&blocks, 0, 1), Some(2));
        assert_eq!(ParsedNote::vertical_target(&blocks, 2, -1), Some(0));
    }

    #[test]
    fn list_items_record_source_lines() {
        let blocks = ParsedNote::parse("1. one\n   - nested\n2. two\n").blocks;
        let NoteBlockKind::List { items, .. } = &blocks[0].block else {
            panic!("expected list block");
        };
        assert_eq!(items[0].source_line, 0);
        assert_eq!(items[1].source_line, 2);
        let NoteBlockKind::List { items: nested, .. } = &items[0].blocks[1] else {
            panic!("expected nested list");
        };
        assert_eq!(nested[0].source_line, 1);
    }

    #[test]
    fn frontmatter_title_appears_when_body_has_no_matching_heading() {
        let note = ParsedNote::parse("---\ntitle: Welcome Home\n---\n\nBody\n");
        assert_eq!(note.title, "Welcome Home");
        assert!(matches!(
            &note.blocks[0].block,
            NoteBlockKind::Heading { level: 1, inlines }
                if matches!(inlines.as_slice(), [NoteInline::Text(text)] if text == "Welcome Home")
        ));
        assert_eq!((note.blocks[0].start_line, note.blocks[0].end_line), (1, 2));
        assert!(matches!(
            &note.blocks[1].block,
            NoteBlockKind::Paragraph { .. }
        ));
    }

    #[test]
    fn frontmatter_title_is_not_duplicated_above_matching_heading() {
        let note = ParsedNote::parse("---\ntitle: Welcome Home\n---\n\n# Welcome Home\n\nBody\n");
        assert_eq!(note.blocks.len(), 2);
        assert!(matches!(
            &note.blocks[0].block,
            NoteBlockKind::Heading { level: 1, .. }
        ));
        assert_eq!((note.blocks[0].start_line, note.blocks[0].end_line), (4, 5));
    }

    #[test]
    fn wiki_links_and_embeds_project_to_knowledge_links_and_ignore_code_spans() {
        let note =
            ParsedNote::parse("See [[Alpha#Overview|the overview]], ![[Beta]], and `[[Code]]`.\n");
        let NoteBlockKind::Paragraph { inlines } = &note.blocks[0].block else {
            panic!("expected paragraph");
        };
        assert!(matches!(
            &inlines[1],
            NoteInline::Link {
                knowledge: Some(target),
                inlines,
                ..
            } if target.target == "Alpha#Overview"
                && !target.embed
                && matches!(inlines.as_slice(), [NoteInline::Text(label)] if label == "the overview")
        ));
        assert!(matches!(
            &inlines[3],
            NoteInline::Link {
                knowledge: Some(target),
                ..
            } if target.target == "Beta" && target.embed
        ));
        assert!(matches!(
            &inlines[5],
            NoteInline::Code(code) if code == "[[Code]]"
        ));
    }

    #[test]
    fn byte_to_line_handles_mid_character_and_out_of_bounds_offsets() {
        assert_eq!(ParsedNote::byte_to_line("日本語\nテスト", 1), 0);
        assert_eq!(ParsedNote::byte_to_line("日本語\nテスト", 11), 1);
        assert_eq!(ParsedNote::byte_to_line("😀\n🔥", 2), 0);
        assert_eq!(ParsedNote::byte_to_line("😀\n🔥", 6), 1);
        assert_eq!(ParsedNote::byte_to_line("日本語\n", 999), 1);
    }
}
