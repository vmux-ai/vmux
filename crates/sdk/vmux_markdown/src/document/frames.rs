use std::mem;

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, LinkType, Tag};

use super::{Block, Inline, LinkSyntax, ListItem, TableAlign};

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

impl Frame {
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

    pub(super) fn open_tag(tag: Tag<'_>, line: u32, start: usize, end: usize) -> Self {
        match tag {
            Tag::Paragraph => Self::Para(Vec::new()),
            Tag::Heading { level, .. } => Self::Heading {
                level: Self::heading_level(level),
                start,
                inlines: Vec::new(),
            },
            Tag::BlockQuote(_) => Self::Quote(Vec::new()),
            Tag::List(start_index) => Self::List {
                ordered: start_index.is_some(),
                start: start_index.unwrap_or(1),
                items: Vec::new(),
            },
            Tag::Item => Self::Item {
                source_line: line,
                task: None,
                pending: Vec::new(),
                blocks: Vec::new(),
            },
            Tag::CodeBlock(kind) => {
                let lang = match kind {
                    CodeBlockKind::Fenced(info) => info.to_string(),
                    CodeBlockKind::Indented => String::new(),
                };
                Self::Code {
                    lang,
                    code: String::new(),
                }
            }
            Tag::Emphasis => Self::Emphasis(Vec::new()),
            Tag::Strong => Self::Strong(Vec::new()),
            Tag::Strikethrough => Self::Strikethrough(Vec::new()),
            Tag::Link {
                link_type,
                dest_url,
                id,
                ..
            } => LinkFrame {
                link_type,
                dest_url: dest_url.to_string(),
                ref_id: id.to_string(),
                embed: false,
                start,
                end,
            }
            .build(),
            Tag::Image {
                link_type,
                dest_url,
                id,
                ..
            } => LinkFrame {
                link_type,
                dest_url: dest_url.to_string(),
                ref_id: id.to_string(),
                embed: true,
                start,
                end,
            }
            .build(),
            Tag::Table(aligns) => Self::Table {
                aligns: aligns.into_iter().map(TableAlign::from).collect(),
                header: Vec::new(),
                rows: Vec::new(),
            },
            Tag::TableHead => Self::Head(Vec::new()),
            Tag::TableRow => Self::Row(Vec::new()),
            Tag::TableCell => Self::Cell(Vec::new()),
            Tag::HtmlBlock => Self::Html(String::new()),
            _ => Self::Sink(Vec::new()),
        }
    }
}

struct LinkFrame {
    link_type: LinkType,
    dest_url: String,
    ref_id: String,
    embed: bool,
    start: usize,
    end: usize,
}

impl LinkFrame {
    fn build(self) -> Frame {
        if self.embed && !matches!(self.link_type, LinkType::WikiLink { .. }) {
            return Frame::Image {
                src: self.dest_url,
                ref_id: self.ref_id,
                alt: String::new(),
                start: self.start,
                end: self.end,
                last_child_end: self.start,
                link_type: self.link_type,
            };
        }
        let (syntax, has_pothole) = match self.link_type {
            LinkType::WikiLink { has_pothole } => (LinkSyntax::Wiki, has_pothole),
            _ => (LinkSyntax::Markdown, false),
        };
        Frame::Link {
            syntax,
            link_type: self.link_type,
            href: self.dest_url,
            ref_id: self.ref_id,
            embed: self.embed,
            has_pothole,
            start: self.start,
            end: self.end,
            last_child_end: self.start,
            inlines: Vec::new(),
        }
    }
}

pub(super) struct FrameStack {
    pub(super) frames: Vec<Frame>,
}

impl FrameStack {
    pub(super) fn new() -> Self {
        Self {
            frames: vec![Frame::Doc(Vec::new())],
        }
    }

    pub(super) fn inside_link_or_code(&self) -> bool {
        self.frames.iter().any(|frame| {
            matches!(
                frame,
                Frame::Link { .. } | Frame::Image { .. } | Frame::Code { .. } | Frame::Sink(_)
            )
        })
    }

    pub(super) fn track_link_child_end(&mut self, end: usize, event: &Event<'_>) {
        if matches!(event, Event::Start(_) | Event::End(_)) {
            return;
        }
        self.advance_parent_link_end(end);
    }

    pub(super) fn advance_parent_link_end(&mut self, child_end: usize) {
        for frame in self.frames.iter_mut().rev() {
            match frame {
                Frame::Link { last_child_end, .. } | Frame::Image { last_child_end, .. } => {
                    *last_child_end = (*last_child_end).max(child_end);
                    break;
                }
                _ => {}
            }
        }
    }

    pub(super) fn push_inline(&mut self, inline: Inline) {
        match self.frames.last_mut() {
            Some(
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
            ) => inlines.push(inline),
            Some(Frame::Image { alt, .. }) => {
                alt.push_str(&Inline::plain_text(&[inline]));
            }
            _ => {}
        }
    }

    pub(super) fn push_block(&mut self, block: Block) {
        match self.frames.last_mut() {
            Some(Frame::Doc(blocks) | Frame::Quote(blocks) | Frame::Sink(blocks)) => {
                blocks.push(block);
            }
            Some(Frame::Item {
                pending, blocks, ..
            }) => {
                if !pending.is_empty() {
                    blocks.push(Block::Paragraph {
                        inlines: mem::take(pending),
                    });
                }
                blocks.push(block);
            }
            _ => {}
        }
    }
}
