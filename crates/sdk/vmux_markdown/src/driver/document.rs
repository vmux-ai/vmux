use std::collections::HashMap;
use std::ops::Range;

use builder::{DocumentBuilder, DocumentBuilderMut};
use pulldown_cmark::{Alignment, Options, Parser};

use super::frontmatter::FrontmatterMetadata;

mod builder;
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

impl Inline {
    pub fn plain_text(inlines: &[Self]) -> String {
        let mut output = String::new();
        Self::append_text(inlines, &mut output);
        output
    }

    fn append_text(inlines: &[Self], output: &mut String) {
        for inline in inlines {
            match inline {
                Self::Text(text) | Self::Code(text) => output.push_str(text),
                Self::Strong(children)
                | Self::Emphasis(children)
                | Self::Strikethrough(children)
                | Self::Link {
                    inlines: children, ..
                }
                | Self::WikiLink {
                    inlines: children, ..
                } => Self::append_text(children, output),
                Self::Image { alt, .. } => output.push_str(alt),
                Self::SoftBreak | Self::HardBreak => output.push(' '),
            }
        }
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

    pub fn slugify(input: &str) -> String {
        let mut out = String::new();
        let mut prev_dash = false;
        for character in input.chars() {
            if character.is_alphanumeric() {
                out.extend(character.to_lowercase());
                prev_dash = false;
            } else if !out.is_empty() && !prev_dash {
                out.push('-');
                prev_dash = true;
            }
        }
        out.trim_end_matches('-').to_string()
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

impl DocumentLink {
    pub fn split_target(target: &str) -> (String, Option<String>) {
        let trimmed = target.trim();
        match trimmed.split_once('#') {
            Some((note, anchor)) => {
                let anchor = anchor.trim();
                let anchor = (!anchor.is_empty()).then(|| anchor.to_string());
                (note.trim().to_string(), anchor)
            }
            None => (trimmed.to_string(), None),
        }
    }

    pub fn is_internal_markdown_href(href: &str, embed: bool) -> bool {
        let trimmed = href.trim();
        if trimmed.is_empty() {
            return false;
        }
        if trimmed.starts_with('#') {
            return !embed && trimmed.len() > 1;
        }
        if trimmed.starts_with('/') || trimmed.starts_with("//") || Self::has_url_scheme(trimmed) {
            return false;
        }
        let path_part = trimmed.split(['#', '?']).next().unwrap_or_default().trim();
        if path_part.is_empty() || path_part.ends_with('/') {
            return false;
        }
        let file_name = path_part.rsplit('/').next().unwrap_or(path_part);
        if file_name.is_empty() || file_name == "." || file_name == ".." {
            return false;
        }
        match file_name.rsplit_once('.') {
            Some((stem, extension)) if !stem.is_empty() => matches!(
                extension.to_ascii_lowercase().as_str(),
                "md" | "markdown" | "mdx"
            ),
            _ => !embed,
        }
    }

    pub fn is_internal_knowledge(&self) -> bool {
        match self.syntax {
            LinkSyntax::Wiki => true,
            LinkSyntax::Markdown => Self::is_internal_markdown_href(&self.raw_target, self.embed),
        }
    }

    fn has_url_scheme(value: &str) -> bool {
        let Some(colon) = value.find(':') else {
            return false;
        };
        if colon == 0 {
            return false;
        }
        let prefix = &value[..colon];
        let mut chars = prefix.chars();
        let Some(first) = chars.next() else {
            return false;
        };
        if !first.is_ascii_alphabetic() {
            return false;
        }
        chars.all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '+' | '-' | '.')
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MarkdownDocument {
    pub frontmatter: FrontmatterMetadata,
    pub blocks: Vec<PositionedBlock>,
    pub headings: Vec<Heading>,
    pub block_anchors: Vec<BlockAnchor>,
    pub links: Vec<DocumentLink>,
}

impl MarkdownDocument {
    pub fn parse_with_options(source: &str, options: Options) -> Self {
        let frontmatter = FrontmatterMetadata::parse(source);
        let body = &source[frontmatter.body_offset..];
        let line_starts = Self::line_start_offsets(source);
        let parser = Parser::new_ext(body, options).into_offset_iter();
        let ref_defs = Self::collect_ref_defs(source, frontmatter.body_offset, &parser);
        let mut builder = DocumentBuilder::new(source, &line_starts, ref_defs);
        for (event, range) in parser {
            let start = frontmatter.body_offset + range.start;
            let end = frontmatter.body_offset + range.end;
            DocumentBuilderMut(&mut builder).handle_event(event, start, end);
        }
        builder.finish(frontmatter)
    }

    fn collect_ref_defs(
        source: &str,
        body_offset: usize,
        parser: &pulldown_cmark::OffsetIter<'_>,
    ) -> HashMap<String, Range<usize>> {
        let mut defs = HashMap::new();
        for (label, def) in parser.reference_definitions().iter() {
            let start = body_offset + def.span.start;
            let end = body_offset + def.span.end;
            if let Some((dest_start, dest_end)) =
                DocumentBuilder::find_reference_destination(source, start, end)
            {
                defs.insert(label.to_ascii_lowercase(), dest_start..dest_end);
            }
        }
        defs
    }

    pub fn internal_links(&self) -> Vec<DocumentLink> {
        let mut out = Vec::new();
        for link in &self.links {
            if link.is_internal_knowledge() {
                out.push(link.clone());
            }
        }
        out
    }

    pub fn code_blocks(&self) -> Vec<CodeBlock> {
        let mut out = Vec::new();
        for block in &self.blocks {
            Self::collect_code_blocks(&block.block, &mut out);
        }
        out
    }

    pub fn first_h1(&self) -> Option<&str> {
        for heading in &self.headings {
            if heading.level == 1 && !heading.text.is_empty() {
                return Some(heading.text.as_str());
            }
        }
        None
    }

    fn collect_code_blocks(block: &Block, out: &mut Vec<CodeBlock>) {
        match block {
            Block::CodeBlock(code) => out.push(code.clone()),
            Block::BlockQuote { blocks } => {
                for child in blocks {
                    Self::collect_code_blocks(child, out);
                }
            }
            Block::List { items, .. } => {
                for item in items {
                    for child in &item.blocks {
                        Self::collect_code_blocks(child, out);
                    }
                }
            }
            _ => {}
        }
    }

    pub(crate) fn line_start_offsets(source: &str) -> Vec<usize> {
        let mut offsets = vec![0];
        for (index, byte) in source.bytes().enumerate() {
            if byte == b'\n' {
                offsets.push(index + 1);
            }
        }
        offsets
    }

    pub(crate) fn offset_to_line(line_starts: &[usize], byte: usize) -> u32 {
        match line_starts.binary_search(&byte) {
            Ok(index) => index as u32,
            Err(index) => index.saturating_sub(1) as u32,
        }
    }

    pub(crate) fn line_text<'a>(source: &'a str, line_starts: &[usize], line: u32) -> &'a str {
        let start = line_starts.get(line as usize).copied().unwrap_or(0);
        let end = line_starts
            .get(line as usize + 1)
            .copied()
            .unwrap_or(source.len());
        source[start..end].trim_end_matches(['\r', '\n'])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MarkdownParser;

    #[test]
    fn wiki_links_are_excluded_from_code_html_frontmatter_and_escapes() {
        let source = "---\ntitle: \"[[InFrontmatter]]\"\n---\n\nSee [[Real#Sec|Label]] and ![[Embed]] and `[[InCode]]` and \\[[Escaped]].\n\n```md\n[[InFence]]\n```\n\n<div>[[InHtml]]</div>\n";
        let doc = MarkdownParser::parse_document(source);
        let targets: Vec<_> = doc
            .internal_links()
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
        let doc = MarkdownParser::parse_document(source);
        let internal = doc.internal_links();
        assert_eq!(internal.len(), 2);
        assert_eq!(internal[0].syntax, LinkSyntax::Markdown);
        assert_eq!(internal[0].note, "setup.md");
        assert_eq!(internal[0].anchor.as_deref(), Some("install"));
        assert_eq!(
            &source[internal[0].destination_start..internal[0].destination_end],
            "setup.md#install"
        );
        assert_eq!(internal[1].note, "");
        assert_eq!(internal[1].anchor.as_deref(), Some("intro"));
    }

    #[test]
    fn extracts_headings_and_block_anchors_while_ignoring_code_and_fences() {
        let source = "# Alpha\nvalid ^block-id\n2^10\nx ^ y\n`code ^bad`\n```\n# Hidden\n```\n## **Nested** `heading`\n";
        let doc = MarkdownParser::parse_document(source);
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
        let doc = MarkdownParser::parse_document(source);
        let internal = doc.internal_links();
        assert_eq!(internal.len(), 3);
        assert_eq!(
            &source[internal[0].destination_start..internal[0].destination_end],
            "note.md#sec"
        );
        assert_eq!(
            &source[internal[1].destination_start..internal[1].destination_end],
            "guide.md"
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
            let doc = MarkdownParser::parse_document(source);
            assert!(doc.block_anchors.is_empty(), "source={source:?}");
        }
    }

    #[test]
    fn html_blocks_are_preserved_and_following_thematic_break_keeps_own_span() {
        let source = "<div>\nhello\n</div>\n\n---\n";
        let doc = MarkdownParser::parse_document(source);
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
        let sink_doc = MarkdownParser::parse_document(with_sink);
        assert_eq!(sink_doc.blocks.len(), 1);
        assert_eq!(sink_doc.blocks[0].block, Block::ThematicBreak);
        assert_eq!(sink_doc.blocks[0].source, "---\n");
    }
}
