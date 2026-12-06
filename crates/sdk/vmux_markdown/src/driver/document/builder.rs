use std::collections::HashMap;
use std::ops::Range;

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, LinkType, Tag, TagEnd};

use super::super::frontmatter::FrontmatterMetadata;
use super::{
    Block, BlockAnchor, CodeBlock, DocumentLink, Heading, Inline, LinkSyntax, ListItem,
    MarkdownDocument, PositionedBlock, TableAlign,
};

pub(super) enum Frame {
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
    Html(String),
    Sink(Vec<Block>),
}

pub(super) struct DocumentBuilder<'a> {
    pub(super) source: &'a str,
    pub(super) line_starts: &'a [usize],
    pub(super) ref_defs: HashMap<String, Range<usize>>,
    pub(super) stack: Vec<Frame>,
    ranges: Vec<(usize, usize)>,
    top_start: Option<usize>,
    headings: Vec<Heading>,
    pub(super) block_anchors: Vec<BlockAnchor>,
    pub(super) links: Vec<DocumentLink>,
}

impl<'a> DocumentBuilder<'a> {
    pub(super) fn new(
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

    pub(super) fn handle_event(&mut self, event: Event<'_>, start: usize, end: usize) {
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
            Event::Html(raw) => {
                if let Some(Frame::Html(buffer)) = self.stack.last_mut() {
                    buffer.push_str(&raw);
                } else {
                    self.push_block(Block::Html {
                        raw: raw.to_string(),
                    });
                }
            }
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
            self.top_start = None;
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
            Tag::Table(aligns) => self.stack.push(Frame::Table {
                aligns: aligns.into_iter().map(TableAlign::from).collect(),
                header: Vec::new(),
                rows: Vec::new(),
            }),
            Tag::TableHead => self.stack.push(Frame::Head(Vec::new())),
            Tag::TableRow => self.stack.push(Frame::Row(Vec::new())),
            Tag::TableCell => self.stack.push(Frame::Cell(Vec::new())),
            Tag::HtmlBlock => self.stack.push(Frame::Html(String::new())),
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
            | TagEnd::CodeBlock
            | TagEnd::HtmlBlock => self.end_block_tag(tag, end),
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
            TagEnd::HtmlBlock => {
                if let Some(Frame::Html(raw)) = self.stack.pop() {
                    self.push_block(Block::Html { raw });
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

    pub(super) fn push_inline(&mut self, inline: Inline) {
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

    pub(super) fn finish(self, frontmatter: FrontmatterMetadata) -> MarkdownDocument {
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
