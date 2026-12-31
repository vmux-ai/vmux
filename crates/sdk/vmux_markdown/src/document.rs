use std::fmt;

use builder::DocumentBuilder;
use pulldown_cmark::{Alignment, Options};

use crate::frontmatter::FrontmatterMetadata;

mod builder;
mod frames;
mod lines;
mod links;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableAlign {
    None,
    Left,
    Center,
    Right,
}

impl From<Alignment> for TableAlign {
    fn from(align: Alignment) -> Self {
        match align {
            Alignment::None => Self::None,
            Alignment::Left => Self::Left,
            Alignment::Center => Self::Center,
            Alignment::Right => Self::Right,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkSyntax {
    Wiki,
    Markdown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Inline {
    Text(String),
    Code(String),
    Strong(Vec<Inline>),
    Emphasis(Vec<Inline>),
    Strikethrough(Vec<Inline>),
    Link {
        href: String,
        inlines: Vec<Inline>,
    },
    WikiLink {
        target: String,
        inlines: Vec<Inline>,
        embed: bool,
    },
    Image {
        src: String,
        alt: String,
    },
    SoftBreak,
    HardBreak,
}

impl fmt::Display for Inline {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut stack: Vec<&Self> = vec![self];
        while let Some(inline) = stack.pop() {
            match inline {
                Self::Text(text) | Self::Code(text) => f.write_str(text)?,
                Self::Strong(children)
                | Self::Emphasis(children)
                | Self::Strikethrough(children)
                | Self::Link {
                    inlines: children, ..
                }
                | Self::WikiLink {
                    inlines: children, ..
                } => stack.extend(children.iter().rev()),
                Self::Image { alt, .. } => f.write_str(alt)?,
                Self::SoftBreak | Self::HardBreak => f.write_str(" ")?,
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListItem {
    pub source_line: u32,
    pub task: Option<bool>,
    pub blocks: Vec<Block>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeBlock {
    pub lang: String,
    pub code: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    Heading {
        level: u8,
        inlines: Vec<Inline>,
    },
    Paragraph {
        inlines: Vec<Inline>,
    },
    List {
        ordered: bool,
        start: u64,
        items: Vec<ListItem>,
    },
    CodeBlock(CodeBlock),
    BlockQuote {
        blocks: Vec<Block>,
    },
    Table {
        aligns: Vec<TableAlign>,
        header: Vec<Vec<Inline>>,
        rows: Vec<Vec<Vec<Inline>>>,
    },
    ThematicBreak,
    Html {
        raw: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PositionedBlock {
    pub start: usize,
    pub end: usize,
    pub start_line: u32,
    pub end_line: u32,
    pub source: String,
    pub block: Block,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heading {
    pub level: u8,
    pub text: String,
    pub slug: String,
    pub line: u32,
    pub end_line: u32,
    pub start: usize,
    pub end: usize,
}

impl Heading {
    pub const OPEN_END: u32 = u32::MAX;
}

impl From<&str> for Heading {
    fn from(input: &str) -> Self {
        let mut slug = String::new();
        let mut prev_dash = false;
        for character in input.chars() {
            if character.is_alphanumeric() {
                slug.extend(character.to_lowercase());
                prev_dash = false;
            } else if !slug.is_empty() && !prev_dash {
                slug.push('-');
                prev_dash = true;
            }
        }
        Self {
            level: 0,
            text: input.to_string(),
            slug: slug.trim_end_matches('-').to_string(),
            line: 0,
            end_line: Self::OPEN_END,
            start: 0,
            end: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockAnchor {
    pub id: String,
    pub line: u32,
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentLink {
    pub syntax: LinkSyntax,
    pub start: usize,
    pub end: usize,
    pub destination_start: usize,
    pub destination_end: usize,
    pub line: u32,
    pub preview: String,
    pub raw_target: String,
    pub note: String,
    pub anchor: Option<String>,
    pub label: Option<String>,
    pub embed: bool,
}

impl From<&str> for DocumentLink {
    fn from(target: &str) -> Self {
        let trimmed = target.trim();
        let (note, anchor) = match trimmed.split_once('#') {
            Some((note, anchor)) => {
                let anchor = anchor.trim();
                let anchor = (!anchor.is_empty()).then(|| anchor.to_string());
                (note.trim().to_string(), anchor)
            }
            None => (trimmed.to_string(), None),
        };
        Self {
            syntax: LinkSyntax::Wiki,
            start: 0,
            end: 0,
            destination_start: 0,
            destination_end: 0,
            line: 0,
            preview: String::new(),
            raw_target: trimmed.to_string(),
            note,
            anchor,
            label: None,
            embed: false,
        }
    }
}

impl TryFrom<(&str, bool)> for DocumentLink {
    type Error = ();

    fn try_from((href, embed): (&str, bool)) -> Result<Self, Self::Error> {
        let trimmed = href.trim();
        if trimmed.is_empty() {
            return Err(());
        }
        let internal = if trimmed.starts_with('#') {
            !embed && trimmed.len() > 1
        } else {
            let has_scheme = trimmed.split_once(':').is_some_and(|(prefix, _)| {
                let mut chars = prefix.chars();
                chars
                    .next()
                    .is_some_and(|first| first.is_ascii_alphabetic())
                    && chars.all(|character| {
                        character.is_ascii_alphanumeric() || matches!(character, '+' | '-' | '.')
                    })
            });
            if trimmed.starts_with('/') || trimmed.starts_with("//") || has_scheme {
                false
            } else {
                let path_part = trimmed.split(['#', '?']).next().unwrap_or_default().trim();
                if path_part.is_empty() || path_part.ends_with('/') {
                    false
                } else {
                    let file_name = path_part.rsplit('/').next().unwrap_or(path_part);
                    if file_name.is_empty() || file_name == "." || file_name == ".." {
                        false
                    } else {
                        match file_name.rsplit_once('.') {
                            Some((stem, extension)) if !stem.is_empty() => matches!(
                                extension.to_ascii_lowercase().as_str(),
                                "md" | "markdown" | "mdx"
                            ),
                            _ => !embed,
                        }
                    }
                }
            }
        };
        if !internal {
            return Err(());
        }
        let mut link = Self::from(trimmed);
        link.syntax = LinkSyntax::Markdown;
        link.embed = embed;
        Ok(link)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Document {
    pub frontmatter: FrontmatterMetadata,
    pub blocks: Vec<PositionedBlock>,
    pub headings: Vec<Heading>,
    pub block_anchors: Vec<BlockAnchor>,
    pub links: Vec<DocumentLink>,
}

impl From<(&str, Options)> for Document {
    fn from((source, options): (&str, Options)) -> Self {
        Self::from(DocumentBuilder { source, options })
    }
}

impl From<&Document> for Vec<DocumentLink> {
    fn from(document: &Document) -> Self {
        let mut out = Self::new();
        for link in &document.links {
            let internal = match link.syntax {
                LinkSyntax::Wiki => true,
                LinkSyntax::Markdown => {
                    DocumentLink::try_from((link.raw_target.as_str(), link.embed)).is_ok()
                }
            };
            if internal {
                out.push(link.clone());
            }
        }
        out
    }
}

impl<'a> TryFrom<&'a Document> for &'a str {
    type Error = ();

    fn try_from(document: &'a Document) -> Result<Self, Self::Error> {
        for heading in &document.headings {
            if heading.level == 1 && !heading.text.is_empty() {
                return Ok(heading.text.as_str());
            }
        }
        Err(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Parser as MarkdownParser;

    #[test]
    fn wiki_links_are_excluded_from_code_html_frontmatter_and_escapes() {
        let source = "---\ntitle: \"[[InFrontmatter]]\"\n---\n\nSee [[Real#Sec|Label]] and ![[Embed]] and `[[InCode]]` and \\[[Escaped]].\n\n```md\n[[InFence]]\n```\n\n<div>[[InHtml]]</div>\n";
        let doc = Document::from((MarkdownParser::DOCUMENT, source));
        let targets: Vec<_> = Vec::<DocumentLink>::from(&doc)
            .into_iter()
            .map(|link| (link.note, link.anchor, link.label, link.embed))
            .collect();
        assert_eq!(
            targets,
            vec![
                (
                    "Real".to_string(),
                    Some("Sec".to_string()),
                    Some("Label".to_string()),
                    false
                ),
                ("Embed".to_string(), None, None, true),
            ]
        );
    }

    #[test]
    fn extracts_internal_relative_markdown_links_with_exact_destination_spans() {
        let source = "Read [**Setup**](setup.md#install \"Guide\"), [Self](#intro), [Web](https://vmux.ai), and ![Pic](pic.png).\n";
        let doc = Document::from((MarkdownParser::DOCUMENT, source));
        let internal = Vec::<DocumentLink>::from(&doc);
        assert_eq!(internal.len(), 2);
        assert_eq!(internal[0].syntax, LinkSyntax::Markdown);
        assert_eq!(internal[0].note, "setup.md");
        assert_eq!(internal[0].anchor.as_deref(), Some("install"));
        assert_eq!(
            source.get(internal[0].destination_start..internal[0].destination_end),
            Some("setup.md#install")
        );
        assert_eq!(internal[1].note, "");
        assert_eq!(internal[1].anchor.as_deref(), Some("intro"));
    }

    #[test]
    fn extracts_headings_and_block_anchors_while_ignoring_code_and_fences() {
        let source = "# Alpha\nvalid ^block-id\n2^10\nx ^ y\n`code ^bad`\n```\n# Hidden\n```\n## **Nested** `heading`\n";
        let doc = Document::from((MarkdownParser::DOCUMENT, source));
        assert_eq!(doc.headings.len(), 2);
        assert_eq!(doc.headings[0].text, "Alpha");
        assert_eq!(doc.headings[0].line, 0);
        assert_eq!(doc.headings[1].text, "Nested heading");
        assert_eq!(doc.headings[1].slug, "nested-heading");
        assert_eq!(doc.headings[1].line, 8);
        assert_eq!(doc.block_anchors.len(), 1);
        assert_eq!(doc.block_anchors[0].id, "block-id");
        assert_eq!(doc.block_anchors[0].line, 1);
    }

    #[test]
    fn image_inside_link_label_and_reference_links_record_exact_destinations() {
        let source = "Click [![x](pic.png)](note.md#sec) and [Read][guide] plus [Again][guide].\n\n[guide]: guide.md \"Tip\"\n";
        let doc = Document::from((MarkdownParser::DOCUMENT, source));
        let internal = Vec::<DocumentLink>::from(&doc);
        assert_eq!(internal.len(), 3);
        assert_eq!(
            source.get(internal[0].destination_start..internal[0].destination_end),
            Some("note.md#sec")
        );
        assert_eq!(
            source.get(internal[1].destination_start..internal[1].destination_end),
            Some("guide.md")
        );
        assert_eq!(
            (internal[1].destination_start, internal[1].destination_end),
            (internal[2].destination_start, internal[2].destination_end)
        );
    }

    #[test]
    fn unicode_whitespace_lines_do_not_panic_during_anchor_extraction() {
        for source in [
            "  \u{3000}",
            "# \u{3000}",
            "- \u{3000}",
            "> \u{3000}",
            "  \u{00a0}",
        ] {
            let doc = Document::from((MarkdownParser::DOCUMENT, source));
            assert!(doc.block_anchors.is_empty(), "source={source:?}");
        }
    }

    #[test]
    fn html_blocks_are_preserved_and_following_thematic_break_keeps_own_span() {
        let source = "<div>\nhello\n</div>\n\n---\n";
        let doc = Document::from((MarkdownParser::DOCUMENT, source));
        assert_eq!(doc.blocks.len(), 2);
        assert_eq!(
            doc.blocks[0].block,
            Block::Html {
                raw: "<div>\nhello\n</div>\n".to_string(),
            }
        );
        assert_eq!(doc.blocks[0].source, "<div>\nhello\n</div>\n");
        assert_eq!(doc.blocks[1].block, Block::ThematicBreak);
        assert_eq!(doc.blocks[1].source, "---\n");

        let with_sink = "[^1]: note\n\n---\n";
        let sink_doc = Document::from((MarkdownParser::DOCUMENT, with_sink));
        assert_eq!(sink_doc.blocks.len(), 1);
        assert_eq!(sink_doc.blocks[0].block, Block::ThematicBreak);
        assert_eq!(sink_doc.blocks[0].source, "---\n");
    }
}
