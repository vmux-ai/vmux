use std::collections::HashMap;
use std::ops::Range;

use pulldown_cmark::{Event, TagEnd};

use crate::frontmatter::FrontmatterMetadata;

use super::frames::{Frame, FrameStack};
use super::lines::{AnchorCandidate, SourceLines};
use super::links::{LinkRecorder, LinkSpan};
use super::{
    Block, BlockAnchor, CodeBlock, DocumentLink, Heading, Inline, LinkSyntax, ListItem,
    MarkdownDocument, PositionedBlock,
};

pub(super) struct DocumentBuilder<'a> {
    lines: SourceLines<'a>,
    frames: FrameStack,
    links: LinkRecorder,
    headings: HeadingCollector,
    ranges: BlockRanges,
    block_anchors: Vec<BlockAnchor>,
}

impl<'a> DocumentBuilder<'a> {
    pub(super) fn new(lines: SourceLines<'a>, ref_defs: HashMap<String, Range<usize>>) -> Self {
        Self {
            lines,
            frames: FrameStack::new(),
            links: LinkRecorder::new(ref_defs),
            headings: HeadingCollector::default(),
            ranges: BlockRanges::default(),
            block_anchors: Vec::new(),
        }
    }

    pub(super) fn handle_event(&mut self, event: Event<'_>, start: usize, end: usize) {
        if self.frames.frames.len() == 1 && matches!(&event, Event::Start(_)) {
            self.ranges.top_start = Some(start);
        }
        self.frames.track_link_child_end(end, &event);
        match event {
            Event::Start(tag) => {
                let line = self.lines.offset_to_line(start);
                self.frames
                    .frames
                    .push(Frame::open_tag(tag, line, start, end));
            }
            Event::End(tag) => ClosedTag { tag, end }.apply(
                &mut self.frames,
                &self.lines,
                &mut self.links,
                &mut self.headings,
            ),
            Event::Text(text) => TextEvent(&text).apply(
                &mut self.frames,
                &self.lines,
                &mut self.block_anchors,
                start,
                end,
            ),
            Event::Code(code) => self.frames.push_inline(Inline::Code(code.to_string())),
            Event::SoftBreak => self.frames.push_inline(Inline::SoftBreak),
            Event::HardBreak => self.frames.push_inline(Inline::HardBreak),
            Event::Rule => self.frames.push_block(Block::ThematicBreak),
            Event::TaskListMarker(checked) => {
                if let Some(Frame::Item { task, .. }) = self.frames.frames.last_mut() {
                    *task = Some(checked);
                }
            }
            Event::Html(raw) => {
                if let Some(Frame::Html(buffer)) = self.frames.frames.last_mut() {
                    buffer.push_str(&raw);
                } else {
                    self.frames.push_block(Block::Html {
                        raw: raw.to_string(),
                    });
                }
            }
            Event::InlineHtml(raw) => self.frames.push_inline(Inline::Text(raw.to_string())),
            Event::FootnoteReference(label) => {
                self.frames.push_inline(Inline::Text(format!("[^{label}]")));
            }
            _ => {}
        }
        self.ranges.record_completed(&self.frames, start, end);
    }

    pub(super) fn finish(self, frontmatter: FrontmatterMetadata) -> MarkdownDocument {
        let blocks = match self.frames.frames.into_iter().next() {
            Some(Frame::Doc(blocks)) => blocks,
            _ => Vec::new(),
        };
        MarkdownDocument {
            frontmatter,
            blocks: self.ranges.position_blocks(&self.lines, blocks),
            headings: self.headings.headings,
            block_anchors: self.block_anchors,
            links: self.links.links,
        }
    }
}

#[derive(Default)]
struct BlockRanges {
    ranges: Vec<(usize, usize)>,
    top_start: Option<usize>,
}

impl BlockRanges {
    fn record_completed(&mut self, frames: &FrameStack, start: usize, end: usize) {
        if frames.frames.len() != 1 {
            return;
        }
        let block_count = match frames.frames.first() {
            Some(Frame::Doc(blocks)) => blocks.len(),
            _ => 0,
        };
        while self.ranges.len() < block_count {
            self.ranges
                .push((self.top_start.take().unwrap_or(start), end));
        }
        self.top_start = None;
    }

    fn position_blocks(self, lines: &SourceLines<'_>, blocks: Vec<Block>) -> Vec<PositionedBlock> {
        let mut positioned = Vec::with_capacity(blocks.len());
        for (block, (start, end)) in blocks.into_iter().zip(self.ranges) {
            positioned.push(PositionedBlock {
                start,
                end,
                start_line: lines.offset_to_line(start),
                end_line: lines.offset_to_line(end.saturating_sub(1)) + 1,
                source: lines
                    .source()
                    .get(start..end)
                    .unwrap_or_default()
                    .to_string(),
                block,
            });
        }
        positioned
    }
}

struct TextEvent<'a>(&'a str);

impl TextEvent<'_> {
    fn apply(
        self,
        frames: &mut FrameStack,
        lines: &SourceLines<'_>,
        block_anchors: &mut Vec<BlockAnchor>,
        start: usize,
        end: usize,
    ) {
        match frames.frames.last_mut() {
            Some(Frame::Code { code, .. }) => {
                code.push_str(self.0);
                return;
            }
            Some(Frame::Image { alt, .. }) => {
                alt.push_str(self.0);
                return;
            }
            Some(Frame::Sink(_)) => return,
            _ => {}
        }
        if !frames.inside_link_or_code() {
            AnchorCandidate { start, end }.extract(lines, block_anchors);
        }
        frames.push_inline(Inline::Text(self.0.to_string()));
    }
}

struct ClosedTag {
    tag: TagEnd,
    end: usize,
}

impl ClosedTag {
    fn apply(
        self,
        frames: &mut FrameStack,
        lines: &SourceLines<'_>,
        links: &mut LinkRecorder,
        headings: &mut HeadingCollector,
    ) {
        match self.tag {
            TagEnd::Paragraph
            | TagEnd::Heading(_)
            | TagEnd::BlockQuote(_)
            | TagEnd::List(_)
            | TagEnd::Item
            | TagEnd::CodeBlock
            | TagEnd::HtmlBlock => {
                ClosedBlockTag {
                    tag: self.tag,
                    end: self.end,
                }
                .apply(frames, lines, headings);
            }
            TagEnd::Emphasis
            | TagEnd::Strong
            | TagEnd::Strikethrough
            | TagEnd::Link
            | TagEnd::Image => {
                ClosedInlineTag { tag: self.tag }.apply(frames, lines, links);
            }
            TagEnd::Table | TagEnd::TableHead | TagEnd::TableRow | TagEnd::TableCell => {
                ClosedTableTag { tag: self.tag }.apply(frames);
            }
            _ => {
                frames.frames.pop();
            }
        }
    }
}

#[derive(Default)]
struct HeadingCollector {
    headings: Vec<Heading>,
}

impl HeadingCollector {
    fn record(
        &mut self,
        lines: &SourceLines<'_>,
        level: u8,
        start: usize,
        end: usize,
        inlines: &[Inline],
    ) {
        let text = Inline::plain_text(inlines).trim().to_string();
        if text.is_empty() {
            return;
        }
        let line = lines.offset_to_line(start);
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
}

struct ClosedBlockTag {
    tag: TagEnd,
    end: usize,
}

impl ClosedBlockTag {
    fn apply(
        self,
        frames: &mut FrameStack,
        lines: &SourceLines<'_>,
        headings: &mut HeadingCollector,
    ) {
        match self.tag {
            TagEnd::Paragraph => {
                if let Some(Frame::Para(inlines)) = frames.frames.pop() {
                    frames.push_block(Block::Paragraph { inlines });
                }
            }
            TagEnd::Heading(_) => {
                if let Some(Frame::Heading {
                    level,
                    start,
                    inlines,
                }) = frames.frames.pop()
                {
                    headings.record(lines, level, start, self.end, &inlines);
                    frames.push_block(Block::Heading { level, inlines });
                }
            }
            TagEnd::BlockQuote(_) => {
                if let Some(Frame::Quote(blocks)) = frames.frames.pop() {
                    frames.push_block(Block::BlockQuote { blocks });
                }
            }
            TagEnd::List(_) => {
                if let Some(Frame::List {
                    ordered,
                    start,
                    items,
                }) = frames.frames.pop()
                {
                    frames.push_block(Block::List {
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
                }) = frames.frames.pop()
                {
                    if !pending.is_empty() {
                        blocks.push(Block::Paragraph { inlines: pending });
                    }
                    if let Some(Frame::List { items, .. }) = frames.frames.last_mut() {
                        items.push(ListItem {
                            source_line,
                            task,
                            blocks,
                        });
                    }
                }
            }
            TagEnd::CodeBlock => {
                if let Some(Frame::Code { lang, code }) = frames.frames.pop() {
                    frames.push_block(Block::CodeBlock(CodeBlock { lang, code }));
                }
            }
            TagEnd::HtmlBlock => {
                if let Some(Frame::Html(raw)) = frames.frames.pop() {
                    frames.push_block(Block::Html { raw });
                }
            }
            _ => {}
        }
    }
}

struct ClosedInlineTag {
    tag: TagEnd,
}

impl ClosedInlineTag {
    fn apply(self, frames: &mut FrameStack, lines: &SourceLines<'_>, links: &mut LinkRecorder) {
        match self.tag {
            TagEnd::Emphasis => {
                if let Some(Frame::Emphasis(inlines)) = frames.frames.pop() {
                    frames.push_inline(Inline::Emphasis(inlines));
                }
            }
            TagEnd::Strong => {
                if let Some(Frame::Strong(inlines)) = frames.frames.pop() {
                    frames.push_inline(Inline::Strong(inlines));
                }
            }
            TagEnd::Strikethrough => {
                if let Some(Frame::Strikethrough(inlines)) = frames.frames.pop() {
                    frames.push_inline(Inline::Strikethrough(inlines));
                }
            }
            TagEnd::Link | TagEnd::Image => Self::end_link_or_image(frames, lines, links),
            _ => {}
        }
    }

    fn end_link_or_image(
        frames: &mut FrameStack,
        lines: &SourceLines<'_>,
        links: &mut LinkRecorder,
    ) {
        match frames.frames.pop() {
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
                frames.advance_parent_link_end(end);
                let span = LinkSpan {
                    link_type,
                    start,
                    end,
                    last_child_end,
                    embed,
                };
                match syntax {
                    LinkSyntax::Wiki => {
                        let inline = links.finish_wiki(lines, &href, has_pothole, span, inlines);
                        frames.push_inline(inline);
                    }
                    LinkSyntax::Markdown => {
                        let label_text = Inline::plain_text(&inlines);
                        let label = (!label_text.trim().is_empty()).then_some(label_text);
                        links.record_markdown(lines, &href, &ref_id, label, span);
                        frames.push_inline(Inline::Link { href, inlines });
                    }
                }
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
                frames.advance_parent_link_end(end);
                if DocumentLink::is_internal_markdown_href(&src, true) {
                    let span = LinkSpan {
                        link_type,
                        start,
                        end,
                        last_child_end,
                        embed: true,
                    };
                    links.record_markdown(lines, &src, &ref_id, Some(alt.clone()), span);
                }
                frames.push_inline(Inline::Image { src, alt });
            }
            _ => {}
        }
    }
}

struct ClosedTableTag {
    tag: TagEnd,
}

impl ClosedTableTag {
    fn apply(self, frames: &mut FrameStack) {
        match self.tag {
            TagEnd::Table => {
                if let Some(Frame::Table {
                    aligns,
                    header,
                    rows,
                }) = frames.frames.pop()
                {
                    frames.push_block(Block::Table {
                        aligns,
                        header,
                        rows,
                    });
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
    }
}
