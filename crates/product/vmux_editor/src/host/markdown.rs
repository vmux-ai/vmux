#[cfg(test)]
use std::path::Path;

use vmux_api::knowledge::{KnowledgeProperty, KnowledgePropertyKind};
use vmux_contract::event::{
    FilePropertyEdit, NoteBlock, NoteBlockKind, NoteInline, NoteLinkTarget, NoteListItem,
    NoteTableAlign,
};
use vmux_markdown::{
    Block, FrontmatterMetadata, FrontmatterProperty, Inline, ListItem, Parser as MarkdownParser,
    PropertyKind, TableAlign,
};

use crate::host::highlight::HighlightedSnippet;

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

impl From<FrontmatterMetadata> for MarkdownMetadata {
    fn from(frontmatter: FrontmatterMetadata) -> Self {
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

pub(crate) struct FrontmatterPropertyPatch<'a>(pub(crate) &'a FilePropertyEdit, pub(crate) &'a str);

impl TryFrom<FrontmatterPropertyPatch<'_>> for String {
    type Error = String;

    fn try_from(
        FrontmatterPropertyPatch(edit, text): FrontmatterPropertyPatch<'_>,
    ) -> Result<Self, String> {
        let kind = match edit.kind {
            KnowledgePropertyKind::Text => PropertyKind::Text,
            KnowledgePropertyKind::Number => PropertyKind::Number,
            KnowledgePropertyKind::Checkbox => PropertyKind::Checkbox,
            KnowledgePropertyKind::Date => PropertyKind::Date,
            KnowledgePropertyKind::List => PropertyKind::List,
            KnowledgePropertyKind::Link => PropertyKind::Link,
            KnowledgePropertyKind::Tags => PropertyKind::Tags,
        };
        String::try_from(vmux_markdown::FrontmatterEditor(
            text,
            &vmux_markdown::FrontmatterEdit {
                original_key: &edit.original_key,
                key: &edit.key,
                kind,
                values: &edit.values,
                remove: edit.remove,
            },
        ))
        .map_err(|error| error.to_string())
    }
}

#[cfg(test)]
impl ParsedNote {
    pub(crate) fn parse(text: &str) -> Self {
        Self::from((text, true))
    }
}

impl From<(&str, bool)> for ParsedNote {
    fn from((text, dark): (&str, bool)) -> Self {
        let document = vmux_markdown::Document::from((MarkdownParser::DOCUMENT, text));
        let metadata = MarkdownMetadata::from(document.frontmatter);
        let mut blocks = Vec::with_capacity(document.blocks.len());
        for positioned in document.blocks {
            blocks.push(NoteBlock {
                start_line: positioned.start_line,
                end_line: positioned.end_line,
                source: positioned.source,
                block: ProjectedBlock::from((positioned.block, dark)).0,
            });
        }
        if !metadata.title.is_empty()
            && !blocks.first().is_some_and(|block| {
                let NoteBlockKind::Heading { level: 1, inlines } = &block.block else {
                    return false;
                };
                PlainInlineText::from(inlines.as_slice()).0.trim() == metadata.title.trim()
            })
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
            let body_line = ByteLineOffset::from((text, metadata.body_offset)).0;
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
}

struct ProjectedBlock(NoteBlockKind);

impl From<(Block, bool)> for ProjectedBlock {
    fn from((block, dark): (Block, bool)) -> Self {
        Self(match block {
            Block::Heading { level, inlines } => NoteBlockKind::Heading {
                level,
                inlines: ProjectedInlines::from(inlines).0,
            },
            Block::Paragraph { inlines } => NoteBlockKind::Paragraph {
                inlines: ProjectedInlines::from(inlines).0,
            },
            Block::List {
                ordered,
                start,
                items,
            } => NoteBlockKind::List {
                ordered,
                start,
                items: ProjectedListItems::from((items, dark)).0,
            },
            Block::CodeBlock(code) => {
                let token = code.lang.split_whitespace().next().unwrap_or_default();
                NoteBlockKind::CodeBlock {
                    lines: HighlightedSnippet::from((code.code.as_str(), token, dark)).0,
                    lang: code.lang,
                }
            }
            Block::BlockQuote { blocks } => NoteBlockKind::BlockQuote {
                blocks: blocks
                    .into_iter()
                    .map(|child| Self::from((child, dark)).0)
                    .collect(),
            },
            Block::Table {
                aligns,
                header,
                rows,
            } => NoteBlockKind::Table {
                aligns: aligns
                    .into_iter()
                    .map(|align| ProjectedAlign::from(align).0)
                    .collect(),
                header: header
                    .into_iter()
                    .map(|inlines| ProjectedInlines::from(inlines).0)
                    .collect(),
                rows: rows
                    .into_iter()
                    .map(|row| {
                        row.into_iter()
                            .map(|inlines| ProjectedInlines::from(inlines).0)
                            .collect()
                    })
                    .collect(),
            },
            Block::ThematicBreak => NoteBlockKind::ThematicBreak,
            Block::Html { raw } => NoteBlockKind::Html { raw },
        })
    }
}

struct ProjectedListItems(Vec<NoteListItem>);

impl From<(Vec<ListItem>, bool)> for ProjectedListItems {
    fn from((items, dark): (Vec<ListItem>, bool)) -> Self {
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            let mut blocks = Vec::with_capacity(item.blocks.len());
            for block in item.blocks {
                blocks.push(ProjectedBlock::from((block, dark)).0);
            }
            out.push(NoteListItem {
                source_line: item.source_line,
                task: item.task,
                blocks,
            });
        }
        Self(out)
    }
}

struct ProjectedInlines(Vec<NoteInline>);

impl From<Vec<Inline>> for ProjectedInlines {
    fn from(inlines: Vec<Inline>) -> Self {
        let mut out = Vec::with_capacity(inlines.len());
        for inline in inlines {
            let projected = match inline {
                Inline::Text(text) => NoteInline::Text(text),
                Inline::Code(code) => NoteInline::Code(code),
                Inline::Strong(children) => NoteInline::Strong(Self::from(children).0),
                Inline::Emphasis(children) => NoteInline::Emph(Self::from(children).0),
                Inline::Strikethrough(children) => NoteInline::Strike(Self::from(children).0),
                Inline::Link { href, inlines } => NoteInline::Link {
                    href,
                    inlines: Self::from(inlines).0,
                    knowledge: None,
                },
                Inline::WikiLink {
                    target,
                    inlines,
                    embed,
                } => {
                    let mut children = Self::from(inlines).0;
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
        Self(out)
    }
}

struct ProjectedAlign(NoteTableAlign);

impl From<TableAlign> for ProjectedAlign {
    fn from(align: TableAlign) -> Self {
        Self(match align {
            TableAlign::None => NoteTableAlign::None,
            TableAlign::Left => NoteTableAlign::Left,
            TableAlign::Center => NoteTableAlign::Center,
            TableAlign::Right => NoteTableAlign::Right,
        })
    }
}

struct PlainInlineText(String);

impl From<&[NoteInline]> for PlainInlineText {
    fn from(inlines: &[NoteInline]) -> Self {
        let mut output = String::new();
        let mut stack: Vec<&NoteInline> = inlines.iter().rev().collect();
        while let Some(inline) = stack.pop() {
            match inline {
                NoteInline::Text(text) | NoteInline::Code(text) => output.push_str(text),
                NoteInline::Strong(children)
                | NoteInline::Emph(children)
                | NoteInline::Strike(children)
                | NoteInline::Link {
                    inlines: children, ..
                } => {
                    for child in children.iter().rev() {
                        stack.push(child);
                    }
                }
                NoteInline::Image { alt, .. } => output.push_str(alt),
                NoteInline::SoftBreak | NoteInline::HardBreak => output.push(' '),
            }
        }
        Self(output)
    }
}

struct ByteLineOffset(u32);

impl From<(&str, usize)> for ByteLineOffset {
    fn from((text, offset): (&str, usize)) -> Self {
        let bytes = &text.as_bytes()[..offset.min(text.len())];
        Self(bytes.iter().filter(|&&b| b == b'\n').count() as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_paths() {
        assert!(MarkdownParser::try_from(Path::new("a.md")).is_ok());
        assert!(MarkdownParser::try_from(Path::new("A.MARKDOWN")).is_ok());
        assert!(MarkdownParser::try_from(Path::new("a.mdx")).is_ok());
        assert!(MarkdownParser::try_from(Path::new("a.rs")).is_err());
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
    }

    #[test]
    fn blank_lines_inside_a_fenced_code_block_stay_editable() {
        let blocks = ParsedNote::parse("```text\none\n\ntwo\n```\n\nafter\n").blocks;
        assert_eq!(blocks.len(), 2);
    }

    #[test]
    fn a_paragraph_after_a_loose_list_item_tracks_the_list_content_end() {
        let blocks =
            ParsedNote::parse("- `vmux/` — references.\n\nThis structure is a starting point.\n")
                .blocks;
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].start_line, 0);
        assert_eq!(blocks[1].start_line, 2);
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
        assert_eq!(ByteLineOffset::from(("日本語\nテスト", 1)).0, 0);
        assert_eq!(ByteLineOffset::from(("日本語\nテスト", 11)).0, 1);
        assert_eq!(ByteLineOffset::from(("😀\n🔥", 2)).0, 0);
        assert_eq!(ByteLineOffset::from(("😀\n🔥", 6)).0, 1);
        assert_eq!(ByteLineOffset::from(("日本語\n", 999)).0, 1);
    }
}
