use std::collections::HashMap;
use std::ops::Range;

use pulldown_cmark::{
    Alignment, CodeBlockKind, Event, HeadingLevel, LinkType, Options, Parser, Tag, TagEnd,
};

use crate::frontmatter::FrontmatterMetadata;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableAlign {
    None,
    Left,
    Center,
    Right,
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
            builder.handle_event(event, start, end);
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

enum Frame {
    Doc(Vec<Block>),
    Para(Vec<Inline>),
    Heading {
        level: u8,
        start: usize,
        inlines: Vec<Inline>,
    },
    Quote(Vec<Block>),
    List {
        ordered: bool,
        start: u64,
        items: Vec<ListItem>,
    },
    Item {
        source_line: u32,
        task: Option<bool>,
        pending: Vec<Inline>,
        blocks: Vec<Block>,
    },
    Strong(Vec<Inline>),
    Emphasis(Vec<Inline>),
    Strikethrough(Vec<Inline>),
    Link {
        syntax: LinkSyntax,
        link_type: LinkType,
        href: String,
        ref_id: String,
        embed: bool,
        has_pothole: bool,
        start: usize,
        end: usize,
        last_child_end: usize,
        inlines: Vec<Inline>,
    },
    Image {
        src: String,
        ref_id: String,
        alt: String,
        start: usize,
        end: usize,
        last_child_end: usize,
        link_type: LinkType,
    },
    Code {
        lang: String,
        code: String,
    },
    Table {
        aligns: Vec<TableAlign>,
        header: Vec<Vec<Inline>>,
        rows: Vec<Vec<Vec<Inline>>>,
    },
    Head(Vec<Vec<Inline>>),
    Row(Vec<Vec<Inline>>),
    Cell(Vec<Inline>),
    Sink(Vec<Block>),
}

struct DocumentBuilder<'a> {
    source: &'a str,
    line_starts: &'a [usize],
    ref_defs: HashMap<String, Range<usize>>,
    stack: Vec<Frame>,
    ranges: Vec<(usize, usize)>,
    top_start: Option<usize>,
    headings: Vec<Heading>,
    block_anchors: Vec<BlockAnchor>,
    links: Vec<DocumentLink>,
}

impl<'a> DocumentBuilder<'a> {
    fn new(
        source: &'a str,
        line_starts: &'a [usize],
        ref_defs: HashMap<String, Range<usize>>,
    ) -> Self {
        Self {
            source,
            line_starts,
            ref_defs,
            stack: vec![Frame::Doc(Vec::new())],
            ranges: Vec::new(),
            top_start: None,
            headings: Vec::new(),
            block_anchors: Vec::new(),
            links: Vec::new(),
        }
    }

    fn handle_event(&mut self, event: Event<'_>, start: usize, end: usize) {
        if self.stack.len() == 1 && matches!(&event, Event::Start(_)) {
            self.top_start = Some(start);
        }
        self.track_link_child_end(end, &event);
        match event {
            Event::Start(tag) => self.start_tag(tag, start, end),
            Event::End(tag) => self.end_tag(tag, end),
            Event::Text(text) => self.handle_text(&text, start, end),
            Event::Code(code) => self.push_inline(Inline::Code(code.to_string())),
            Event::SoftBreak => self.push_inline(Inline::SoftBreak),
            Event::HardBreak => self.push_inline(Inline::HardBreak),
            Event::Rule => self.push_block(Block::ThematicBreak),
            Event::TaskListMarker(checked) => {
                if let Some(Frame::Item { task, .. }) = self.stack.last_mut() {
                    *task = Some(checked);
                }
            }
            Event::Html(raw) => self.push_block(Block::Html {
                raw: raw.to_string(),
            }),
            Event::InlineHtml(raw) => self.push_inline(Inline::Text(raw.to_string())),
            Event::FootnoteReference(label) => {
                self.push_inline(Inline::Text(format!("[^{label}]")));
            }
            _ => {}
        }
        if self.stack.len() == 1 {
            let block_count = match self.stack.first() {
                Some(Frame::Doc(blocks)) => blocks.len(),
                _ => 0,
            };
            while self.ranges.len() < block_count {
                self.ranges
                    .push((self.top_start.take().unwrap_or(start), end));
            }
        }
    }

    fn track_link_child_end(&mut self, end: usize, event: &Event<'_>) {
        if matches!(event, Event::Start(_) | Event::End(_)) {
            return;
        }
        for frame in self.stack.iter_mut().rev() {
            match frame {
                Frame::Link { last_child_end, .. } | Frame::Image { last_child_end, .. } => {
                    *last_child_end = (*last_child_end).max(end);
                    break;
                }
                _ => {}
            }
        }
    }

    fn handle_text(&mut self, text: &str, start: usize, end: usize) {
        match self.stack.last_mut() {
            Some(Frame::Code { code, .. }) => {
                code.push_str(text);
                return;
            }
            Some(Frame::Image { alt, .. }) => {
                alt.push_str(text);
                return;
            }
            Some(Frame::Sink(_)) => return,
            _ => {}
        }
        if !self.inside_link_or_code() {
            self.extract_block_anchor(start, end);
        }
        self.push_inline(Inline::Text(text.to_string()));
    }

    fn inside_link_or_code(&self) -> bool {
        self.stack.iter().any(|frame| {
            matches!(
                frame,
                Frame::Link { .. } | Frame::Image { .. } | Frame::Code { .. } | Frame::Sink(_)
            )
        })
    }

    fn extract_block_anchor(&mut self, start: usize, end: usize) {
        if start >= end || end > self.source.len() {
            return;
        }
        let line = MarkdownDocument::offset_to_line(self.line_starts, end.saturating_sub(1));
        let line_start = self.line_starts.get(line as usize).copied().unwrap_or(0);
        let line_end = self
            .line_starts
            .get(line as usize + 1)
            .copied()
            .unwrap_or(self.source.len());
        let line_slice = self.source[line_start..line_end].trim_end_matches(['\r', '\n']);
        let line_trimmed = line_slice.trim_end();
        let line_trimmed_end = line_start + line_trimmed.len();
        if end < line_trimmed_end {
            return;
        }
        let text_end = end.min(line_trimmed_end);
        let segment = &self.source[start.max(line_start)..text_end];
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
        let caret_pos = start.max(line_start) + before.len();
        let preceded_by_space = self.source[line_start..caret_pos]
            .chars()
            .next_back()
            .is_some_and(char::is_whitespace);
        if !preceded_by_space {
            return;
        }
        if self
            .block_anchors
            .iter()
            .any(|anchor| anchor.line == line && anchor.id.eq_ignore_ascii_case(candidate))
        {
            return;
        }
        self.block_anchors.push(BlockAnchor {
            id: candidate.to_string(),
            line,
            start: caret_pos,
            end: text_end,
        });
    }

    fn start_tag(&mut self, tag: Tag<'_>, start: usize, end: usize) {
        match tag {
            Tag::Paragraph => self.stack.push(Frame::Para(Vec::new())),
            Tag::Heading { level, .. } => self.stack.push(Frame::Heading {
                level: Self::heading_level(level),
                start,
                inlines: Vec::new(),
            }),
            Tag::BlockQuote(_) => self.stack.push(Frame::Quote(Vec::new())),
            Tag::List(start_index) => self.stack.push(Frame::List {
                ordered: start_index.is_some(),
                start: start_index.unwrap_or(1),
                items: Vec::new(),
            }),
            Tag::Item => self.stack.push(Frame::Item {
                source_line: MarkdownDocument::offset_to_line(self.line_starts, start),
                task: None,
                pending: Vec::new(),
                blocks: Vec::new(),
            }),
            Tag::CodeBlock(kind) => {
                let lang = match kind {
                    CodeBlockKind::Fenced(info) => info.to_string(),
                    CodeBlockKind::Indented => String::new(),
                };
                self.stack.push(Frame::Code {
                    lang,
                    code: String::new(),
                });
            }
            Tag::Emphasis => self.stack.push(Frame::Emphasis(Vec::new())),
            Tag::Strong => self.stack.push(Frame::Strong(Vec::new())),
            Tag::Strikethrough => self.stack.push(Frame::Strikethrough(Vec::new())),
            Tag::Link {
                link_type,
                dest_url,
                id,
                ..
            } => self.start_link(
                link_type,
                dest_url.to_string(),
                id.to_string(),
                false,
                start,
                end,
            ),
            Tag::Image {
                link_type,
                dest_url,
                id,
                ..
            } => self.start_link(
                link_type,
                dest_url.to_string(),
                id.to_string(),
                true,
                start,
                end,
            ),
            Tag::Table(aligns) => {
                let mut mapped = Vec::with_capacity(aligns.len());
                for align in aligns {
                    mapped.push(Self::table_align(align));
                }
                self.stack.push(Frame::Table {
                    aligns: mapped,
                    header: Vec::new(),
                    rows: Vec::new(),
                });
            }
            Tag::TableHead => self.stack.push(Frame::Head(Vec::new())),
            Tag::TableRow => self.stack.push(Frame::Row(Vec::new())),
            Tag::TableCell => self.stack.push(Frame::Cell(Vec::new())),
            _ => self.stack.push(Frame::Sink(Vec::new())),
        }
    }

    fn end_tag(&mut self, tag: TagEnd, end: usize) {
        match tag {
            TagEnd::Paragraph
            | TagEnd::Heading(_)
            | TagEnd::BlockQuote(_)
            | TagEnd::List(_)
            | TagEnd::Item
            | TagEnd::CodeBlock => self.end_block_tag(tag, end),
            TagEnd::Emphasis
            | TagEnd::Strong
            | TagEnd::Strikethrough
            | TagEnd::Link
            | TagEnd::Image => self.end_inline_tag(tag),
            TagEnd::Table | TagEnd::TableHead | TagEnd::TableRow | TagEnd::TableCell => {
                self.end_table_tag(tag);
            }
            _ => {
                self.stack.pop();
            }
        }
    }

    fn end_block_tag(&mut self, tag: TagEnd, end: usize) {
        match tag {
            TagEnd::Paragraph => {
                if let Some(Frame::Para(inlines)) = self.stack.pop() {
                    self.push_block(Block::Paragraph { inlines });
                }
            }
            TagEnd::Heading(_) => {
                if let Some(Frame::Heading {
                    level,
                    start,
                    inlines,
                }) = self.stack.pop()
                {
                    self.record_heading(level, start, end, &inlines);
                    self.push_block(Block::Heading { level, inlines });
                }
            }
            TagEnd::BlockQuote(_) => {
                if let Some(Frame::Quote(blocks)) = self.stack.pop() {
                    self.push_block(Block::BlockQuote { blocks });
                }
            }
            TagEnd::List(_) => {
                if let Some(Frame::List {
                    ordered,
                    start,
                    items,
                }) = self.stack.pop()
                {
                    self.push_block(Block::List {
                        ordered,
                        start,
                        items,
                    });
                }
            }
            TagEnd::Item => {
                if let Some(Frame::Item {
                    source_line,
                    task,
                    pending,
                    mut blocks,
                }) = self.stack.pop()
                {
                    if !pending.is_empty() {
                        blocks.push(Block::Paragraph { inlines: pending });
                    }
                    if let Some(Frame::List { items, .. }) = self.stack.last_mut() {
                        items.push(ListItem {
                            source_line,
                            task,
                            blocks,
                        });
                    }
                }
            }
            TagEnd::CodeBlock => {
                if let Some(Frame::Code { lang, code }) = self.stack.pop() {
                    self.push_block(Block::CodeBlock(CodeBlock { lang, code }));
                }
            }
            _ => {}
        }
    }

    fn end_inline_tag(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Emphasis => {
                if let Some(Frame::Emphasis(inlines)) = self.stack.pop() {
                    self.push_inline(Inline::Emphasis(inlines));
                }
            }
            TagEnd::Strong => {
                if let Some(Frame::Strong(inlines)) = self.stack.pop() {
                    self.push_inline(Inline::Strong(inlines));
                }
            }
            TagEnd::Strikethrough => {
                if let Some(Frame::Strikethrough(inlines)) = self.stack.pop() {
                    self.push_inline(Inline::Strikethrough(inlines));
                }
            }
            TagEnd::Link | TagEnd::Image => self.end_link_or_image(),
            _ => {}
        }
    }

    fn start_link(
        &mut self,
        link_type: LinkType,
        dest_url: String,
        ref_id: String,
        embed: bool,
        start: usize,
        end: usize,
    ) {
        if embed && !matches!(link_type, LinkType::WikiLink { .. }) {
            self.stack.push(Frame::Image {
                src: dest_url,
                ref_id,
                alt: String::new(),
                start,
                end,
                last_child_end: start,
                link_type,
            });
            return;
        }
        let (syntax, has_pothole) = match link_type {
            LinkType::WikiLink { has_pothole } => (LinkSyntax::Wiki, has_pothole),
            _ => (LinkSyntax::Markdown, false),
        };
        self.stack.push(Frame::Link {
            syntax,
            link_type,
            href: dest_url,
            ref_id,
            embed,
            has_pothole,
            start,
            end,
            last_child_end: start,
            inlines: Vec::new(),
        });
    }

    fn end_link_or_image(&mut self) {
        match self.stack.pop() {
            Some(Frame::Link {
                syntax,
                link_type,
                href,
                ref_id,
                embed,
                has_pothole,
                start,
                end,
                last_child_end,
                inlines,
            }) => {
                self.advance_parent_link_end(end);
                self.finish_link(
                    syntax,
                    link_type,
                    href,
                    ref_id,
                    embed,
                    has_pothole,
                    start,
                    end,
                    last_child_end,
                    inlines,
                );
            }
            Some(Frame::Image {
                src,
                ref_id,
                alt,
                start,
                end,
                last_child_end,
                link_type,
            }) => {
                self.advance_parent_link_end(end);
                if DocumentLink::is_internal_markdown_href(&src, true) {
                    self.record_markdown_link(
                        &src,
                        &ref_id,
                        Some(alt.clone()),
                        true,
                        start,
                        end,
                        last_child_end,
                        link_type,
                    );
                }
                self.push_inline(Inline::Image { src, alt });
            }
            _ => {}
        }
    }

    fn advance_parent_link_end(&mut self, child_end: usize) {
        for frame in self.stack.iter_mut().rev() {
            match frame {
                Frame::Link { last_child_end, .. } | Frame::Image { last_child_end, .. } => {
                    *last_child_end = (*last_child_end).max(child_end);
                    break;
                }
                _ => {}
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_link(
        &mut self,
        syntax: LinkSyntax,
        link_type: LinkType,
        href: String,
        ref_id: String,
        embed: bool,
        has_pothole: bool,
        start: usize,
        end: usize,
        last_child_end: usize,
        inlines: Vec<Inline>,
    ) {
        match syntax {
            LinkSyntax::Wiki => {
                let target = href.trim().to_string();
                let (note, anchor) = DocumentLink::split_target(&target);
                let label = if has_pothole {
                    let text = Inline::plain_text(&inlines);
                    let trimmed = text.trim();
                    (!trimmed.is_empty()).then(|| trimmed.to_string())
                } else {
                    None
                };
                let line = MarkdownDocument::offset_to_line(self.line_starts, start);
                let preview = MarkdownDocument::line_text(self.source, self.line_starts, line)
                    .trim()
                    .chars()
                    .take(240)
                    .collect();
                self.links.push(DocumentLink {
                    syntax: LinkSyntax::Wiki,
                    start,
                    end,
                    destination_start: start,
                    destination_end: end,
                    line,
                    preview,
                    raw_target: target.clone(),
                    note,
                    anchor,
                    label,
                    embed,
                });
                self.push_inline(Inline::WikiLink {
                    target,
                    inlines,
                    embed,
                });
            }
            LinkSyntax::Markdown => {
                let label_text = Inline::plain_text(&inlines);
                let label = (!label_text.trim().is_empty()).then_some(label_text);
                self.record_markdown_link(
                    &href,
                    &ref_id,
                    label,
                    embed,
                    start,
                    end,
                    last_child_end,
                    link_type,
                );
                self.push_inline(Inline::Link { href, inlines });
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn record_markdown_link(
        &mut self,
        href: &str,
        ref_id: &str,
        label: Option<String>,
        embed: bool,
        start: usize,
        end: usize,
        last_child_end: usize,
        link_type: LinkType,
    ) {
        let (destination_start, destination_end) = match link_type {
            LinkType::Inline => {
                Self::find_inline_destination(self.source, start, end, last_child_end)
                    .unwrap_or((0, 0))
            }
            LinkType::Reference | LinkType::Collapsed | LinkType::Shortcut => {
                let key = ref_id.trim().to_ascii_lowercase();
                self.ref_defs
                    .get(&key)
                    .map(|range| (range.start, range.end))
                    .unwrap_or((0, 0))
            }
            _ => (0, 0),
        };
        let (note, anchor) = DocumentLink::split_target(href);
        let line = MarkdownDocument::offset_to_line(self.line_starts, start);
        let preview = MarkdownDocument::line_text(self.source, self.line_starts, line)
            .trim()
            .chars()
            .take(240)
            .collect();
        self.links.push(DocumentLink {
            syntax: LinkSyntax::Markdown,
            start,
            end,
            destination_start,
            destination_end,
            line,
            preview,
            raw_target: href.trim().to_string(),
            note,
            anchor,
            label,
            embed,
        });
    }

    fn find_reference_destination(
        source: &str,
        start: usize,
        end: usize,
    ) -> Option<(usize, usize)> {
        if start >= end || end > source.len() {
            return None;
        }
        let slice = &source[start..end];
        let colon_rel = slice.find("]:")?;
        let mut cursor = start + colon_rel + 2;
        let bytes = source.as_bytes();
        while cursor < end && bytes[cursor].is_ascii_whitespace() {
            cursor += 1;
        }
        if cursor >= end {
            return None;
        }
        if bytes[cursor] == b'<' {
            let dest_start = cursor + 1;
            let mut pos = dest_start;
            while pos < end {
                if bytes[pos] == b'\\' && pos + 1 < end {
                    pos += 2;
                    continue;
                }
                if bytes[pos] == b'>' {
                    return Some((dest_start, pos));
                }
                pos += 1;
            }
            return None;
        }
        let dest_start = cursor;
        let mut pos = dest_start;
        while pos < end && !bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        (pos > dest_start).then_some((dest_start, pos))
    }

    fn find_inline_destination(
        source: &str,
        start: usize,
        end: usize,
        last_child_end: usize,
    ) -> Option<(usize, usize)> {
        if start >= end || end > source.len() {
            return None;
        }
        let search_from = last_child_end.clamp(start, end);
        let tail = &source[search_from..end];
        let open_rel = tail.find("](")?;
        let mut cursor = search_from + open_rel + 2;
        let bytes = source.as_bytes();
        while cursor < end && bytes[cursor].is_ascii_whitespace() {
            cursor += 1;
        }
        if cursor >= end {
            return None;
        }
        if bytes[cursor] == b'<' {
            let dest_start = cursor + 1;
            let mut pos = dest_start;
            while pos < end {
                if bytes[pos] == b'\\' && pos + 1 < end {
                    pos += 2;
                    continue;
                }
                if bytes[pos] == b'>' {
                    return Some((dest_start, pos));
                }
                pos += 1;
            }
            return None;
        }
        let dest_start = cursor;
        let mut depth = 0u32;
        let mut pos = dest_start;
        while pos < end {
            match bytes[pos] {
                b'\\' if pos + 1 < end => {
                    pos += 2;
                    continue;
                }
                b'(' => depth += 1,
                b')' => {
                    if depth == 0 {
                        return Some((dest_start, pos));
                    }
                    depth -= 1;
                }
                byte if byte.is_ascii_whitespace() => {
                    return Some((dest_start, pos));
                }
                _ => {}
            }
            pos += 1;
        }
        None
    }

    fn end_table_tag(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Table => {
                if let Some(Frame::Table {
                    aligns,
                    header,
                    rows,
                }) = self.stack.pop()
                {
                    self.push_block(Block::Table {
                        aligns,
                        header,
                        rows,
                    });
                }
            }
            TagEnd::TableHead => {
                if let Some(Frame::Head(cells)) = self.stack.pop()
                    && let Some(Frame::Table { header, .. }) = self.stack.last_mut()
                {
                    *header = cells;
                }
            }
            TagEnd::TableRow => {
                if let Some(Frame::Row(cells)) = self.stack.pop()
                    && let Some(Frame::Table { rows, .. }) = self.stack.last_mut()
                {
                    rows.push(cells);
                }
            }
            TagEnd::TableCell => {
                if let Some(Frame::Cell(inlines)) = self.stack.pop()
                    && let Some(Frame::Head(cells) | Frame::Row(cells)) = self.stack.last_mut()
                {
                    cells.push(inlines);
                }
            }
            _ => {}
        }
    }

    fn record_heading(&mut self, level: u8, start: usize, end: usize, inlines: &[Inline]) {
        let text = Inline::plain_text(inlines).trim().to_string();
        if text.is_empty() {
            return;
        }
        let line = MarkdownDocument::offset_to_line(self.line_starts, start);
        for open in self.headings.iter_mut().rev() {
            if open.level < level {
                break;
            }
            if open.end_line == Heading::OPEN_END {
                open.end_line = line.saturating_sub(1);
            }
        }
        let slug = Heading::slugify(&text);
        self.headings.push(Heading {
            level,
            text,
            slug,
            line,
            end_line: Heading::OPEN_END,
            start,
            end,
        });
    }

    fn push_inline(&mut self, inline: Inline) {
        if let Some(
            Frame::Para(inlines)
            | Frame::Heading { inlines, .. }
            | Frame::Strong(inlines)
            | Frame::Emphasis(inlines)
            | Frame::Strikethrough(inlines)
            | Frame::Link { inlines, .. }
            | Frame::Cell(inlines)
            | Frame::Item {
                pending: inlines, ..
            },
        ) = self.stack.last_mut()
        {
            inlines.push(inline);
        }
    }

    fn push_block(&mut self, block: Block) {
        match self.stack.last_mut() {
            Some(Frame::Doc(blocks) | Frame::Quote(blocks) | Frame::Sink(blocks)) => {
                blocks.push(block);
            }
            Some(Frame::Item {
                pending, blocks, ..
            }) => {
                if !pending.is_empty() {
                    blocks.push(Block::Paragraph {
                        inlines: std::mem::take(pending),
                    });
                }
                blocks.push(block);
            }
            _ => {}
        }
    }

    fn heading_level(level: HeadingLevel) -> u8 {
        match level {
            HeadingLevel::H1 => 1,
            HeadingLevel::H2 => 2,
            HeadingLevel::H3 => 3,
            HeadingLevel::H4 => 4,
            HeadingLevel::H5 => 5,
            HeadingLevel::H6 => 6,
        }
    }

    fn table_align(align: Alignment) -> TableAlign {
        match align {
            Alignment::None => TableAlign::None,
            Alignment::Left => TableAlign::Left,
            Alignment::Center => TableAlign::Center,
            Alignment::Right => TableAlign::Right,
        }
    }

    fn finish(self, frontmatter: FrontmatterMetadata) -> MarkdownDocument {
        let blocks = match self.stack.into_iter().next() {
            Some(Frame::Doc(blocks)) => blocks,
            _ => Vec::new(),
        };
        let mut positioned = Vec::with_capacity(blocks.len());
        for (block, (start, end)) in blocks.into_iter().zip(self.ranges) {
            positioned.push(PositionedBlock {
                start,
                end,
                start_line: MarkdownDocument::offset_to_line(self.line_starts, start),
                end_line: MarkdownDocument::offset_to_line(self.line_starts, end.saturating_sub(1))
                    + 1,
                source: self.source[start..end].to_string(),
                block,
            });
        }
        MarkdownDocument {
            frontmatter,
            blocks: positioned,
            headings: self.headings,
            block_anchors: self.block_anchors,
            links: self.links,
        }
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
}
