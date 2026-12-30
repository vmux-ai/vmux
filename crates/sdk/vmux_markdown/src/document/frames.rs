use std::fmt::Write;
use std::mem;

use pulldown_cmark::{CodeBlockKind, HeadingLevel, LinkType, Tag, TagEnd};

use super::lines::{AnchorCandidate, SourceLines};
use super::links::LinkSpan;
use super::{Block, BlockAnchor, Inline, LinkSyntax, ListItem, TableAlign};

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
        href: String,
        ref_id: String,
        has_pothole: bool,
        span: LinkSpan,
        inlines: Vec<Inline>,
    },
    Image {
        src: String,
        ref_id: String,
        alt: String,
        span: LinkSpan,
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

impl From<(Tag<'_>, u32, usize, usize)> for Frame {
    fn from((tag, line, start, end): (Tag<'_>, u32, usize, usize)) -> Self {
        match tag {
            Tag::Paragraph => Self::Para(Vec::new()),
            Tag::Heading { level, .. } => Self::Heading {
                level: match level {
                    HeadingLevel::H1 => 1,
                    HeadingLevel::H2 => 2,
                    HeadingLevel::H3 => 3,
                    HeadingLevel::H4 => 4,
                    HeadingLevel::H5 => 5,
                    HeadingLevel::H6 => 6,
                },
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
            } => Self::from(LinkFrame {
                link_type,
                dest_url: dest_url.to_string(),
                ref_id: id.to_string(),
                embed: false,
                start,
                end,
            }),
            Tag::Image {
                link_type,
                dest_url,
                id,
                ..
            } => Self::from(LinkFrame {
                link_type,
                dest_url: dest_url.to_string(),
                ref_id: id.to_string(),
                embed: true,
                start,
                end,
            }),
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

impl From<LinkFrame> for Frame {
    fn from(frame: LinkFrame) -> Self {
        let span = LinkSpan {
            link_type: frame.link_type,
            start: frame.start,
            end: frame.end,
            last_child_end: frame.start,
            embed: frame.embed,
        };
        if frame.embed && !matches!(frame.link_type, LinkType::WikiLink { .. }) {
            return Self::Image {
                src: frame.dest_url,
                ref_id: frame.ref_id,
                alt: String::new(),
                span,
            };
        }
        let (syntax, has_pothole) = match frame.link_type {
            LinkType::WikiLink { has_pothole } => (LinkSyntax::Wiki, has_pothole),
            _ => (LinkSyntax::Markdown, false),
        };
        Self::Link {
            syntax,
            href: frame.dest_url,
            ref_id: frame.ref_id,
            has_pothole,
            span,
            inlines: Vec::new(),
        }
    }
}

pub(super) struct FrameStack {
    pub(super) frames: Vec<Frame>,
}

impl Default for FrameStack {
    fn default() -> Self {
        Self {
            frames: vec![Frame::Doc(Vec::new())],
        }
    }
}

impl Extend<Inline> for FrameStack {
    fn extend<T: IntoIterator<Item = Inline>>(&mut self, iter: T) {
        for inline in iter {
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
                    let _ = write!(alt, "{inline}");
                }
                _ => {}
            }
        }
    }
}

impl Extend<Block> for FrameStack {
    fn extend<T: IntoIterator<Item = Block>>(&mut self, iter: T) {
        for block in iter {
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
}

pub(super) struct TextEvent;

impl
    From<(
        &str,
        &mut FrameStack,
        &SourceLines<'_>,
        &mut Vec<BlockAnchor>,
        usize,
        usize,
    )> for TextEvent
{
    fn from(
        (text, frames, lines, block_anchors, start, end): (
            &str,
            &mut FrameStack,
            &SourceLines<'_>,
            &mut Vec<BlockAnchor>,
            usize,
            usize,
        ),
    ) -> Self {
        match frames.frames.last_mut() {
            Some(Frame::Code { code, .. }) => {
                code.push_str(text);
                return Self;
            }
            Some(Frame::Image { alt, .. }) => {
                alt.push_str(text);
                return Self;
            }
            Some(Frame::Sink(_)) => return Self,
            _ => {}
        }
        let inside_link_or_code = frames.frames.iter().any(|frame| {
            matches!(
                frame,
                Frame::Link { .. } | Frame::Image { .. } | Frame::Code { .. } | Frame::Sink(_)
            )
        });
        if !inside_link_or_code
            && let Ok(anchor) = BlockAnchor::try_from((AnchorCandidate { start, end }, lines))
            && !block_anchors.iter().any(|existing| {
                existing.line == anchor.line && existing.id.eq_ignore_ascii_case(&anchor.id)
            })
        {
            block_anchors.push(anchor);
        }
        frames.extend([Inline::Text(text.to_string())]);
        Self
    }
}

pub(super) struct ClosedTableTag;

impl From<(TagEnd, &mut FrameStack)> for ClosedTableTag {
    fn from((tag, frames): (TagEnd, &mut FrameStack)) -> Self {
        match tag {
            TagEnd::Table => {
                if let Some(Frame::Table {
                    aligns,
                    header,
                    rows,
                }) = frames.frames.pop()
                {
                    frames.extend([Block::Table {
                        aligns,
                        header,
                        rows,
                    }]);
                }
            }
            TagEnd::TableHead => {
                if let Some(Frame::Head(cells)) = frames.frames.pop()
                    && let Some(Frame::Table { header, .. }) = frames.frames.last_mut()
                {
                    *header = cells;
                }
            }
            TagEnd::TableRow => {
                if let Some(Frame::Row(cells)) = frames.frames.pop()
                    && let Some(Frame::Table { rows, .. }) = frames.frames.last_mut()
                {
                    rows.push(cells);
                }
            }
            TagEnd::TableCell => {
                if let Some(Frame::Cell(inlines)) = frames.frames.pop()
                    && let Some(Frame::Head(cells) | Frame::Row(cells)) = frames.frames.last_mut()
                {
                    cells.push(inlines);
                }
            }
            _ => {}
        }
        Self
    }
}
