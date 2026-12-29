use pulldown_cmark::{Event, Options, Parser, TagEnd};

use crate::frontmatter::FrontmatterMetadata;

use super::frames::{Frame, FrameStack};
use super::lines::{AnchorCandidate, SourceLines};
use super::links::{LinkRecorder, LinkSpan, ReferenceDestination};
use super::{
    Block, BlockAnchor, CodeBlock, Document, DocumentLink, Heading, Inline, LinkSyntax, ListItem,
    PositionedBlock,
};

pub(super) struct DocumentBuilder<'a> {
    pub(super) source: &'a str,
    pub(super) options: Options,
}

impl From<DocumentBuilder<'_>> for Document {
    fn from(builder: DocumentBuilder<'_>) -> Self {
        let frontmatter = FrontmatterMetadata::parse(builder.source);
        let body = builder.source.get(frontmatter.body_offset..).unwrap_or("");
        let lines = SourceLines::new(builder.source);
        let parser = Parser::new_ext(body, builder.options).into_offset_iter();
        let ref_defs =
            ReferenceDestination(builder.source).collect_defs(frontmatter.body_offset, &parser);
        let (mut frames, mut links) = (FrameStack::new(), LinkRecorder::new(ref_defs));
        let (mut headings, mut block_anchors) = (Vec::new(), Vec::new());
        let (mut ranges, mut top_start): (Vec<(usize, usize)>, Option<usize>) = (Vec::new(), None);
        for (event, range) in parser {
            let (start, end) = (
                frontmatter.body_offset + range.start,
                frontmatter.body_offset + range.end,
            );
            if frames.frames.len() == 1 && matches!(&event, Event::Start(_)) {
                top_start = Some(start);
            }
            frames.track_link_child_end(end, &event);
            match event {
                Event::Start(tag) => {
                    let line = lines.offset_to_line(start);
                    frames.frames.push(Frame::open_tag(tag, line, start, end));
                }
                Event::End(tag) => {
                    let _ =
                        ClosedTag::from((tag, end, &mut frames, &lines, &mut links, &mut headings));
                }
                Event::Text(text) => {
                    let _ = TextEvent::from((
                        text.as_ref(),
                        &mut frames,
                        &lines,
                        &mut block_anchors,
                        start,
                        end,
                    ));
                }
                Event::Code(code) => frames.push_inline(Inline::Code(code.to_string())),
                Event::SoftBreak => frames.push_inline(Inline::SoftBreak),
                Event::HardBreak => frames.push_inline(Inline::HardBreak),
                Event::Rule => frames.push_block(Block::ThematicBreak),
                Event::TaskListMarker(checked) => {
                    if let Some(Frame::Item { task, .. }) = frames.frames.last_mut() {
                        *task = Some(checked);
                    }
                }
                Event::Html(raw) => {
                    if let Some(Frame::Html(buffer)) = frames.frames.last_mut() {
                        buffer.push_str(&raw);
                    } else {
                        frames.push_block(Block::Html { raw: raw.into() });
                    }
                }
                Event::InlineHtml(raw) => frames.push_inline(Inline::Text(raw.to_string())),
                Event::FootnoteReference(label) => {
                    frames.push_inline(Inline::Text(format!("[^{label}]")));
                }
                _ => {}
            }
            if frames.frames.len() == 1 {
                let count = match frames.frames.first() {
                    Some(Frame::Doc(blocks)) => blocks.len(),
                    _ => 0,
                };
                while ranges.len() < count {
                    ranges.push((top_start.take().unwrap_or(start), end));
                }
                top_start = None;
            }
        }
        let blocks = match frames.frames.into_iter().next() {
            Some(Frame::Doc(blocks)) => blocks,
            _ => Vec::new(),
        };
        let blocks = Vec::from(BlockRanges {
            lines: &lines,
            blocks,
            ranges,
        });
        Self {
            frontmatter,
            blocks,
            headings,
            block_anchors,
            links: links.links,
        }
    }
}

struct BlockRanges<'a> {
    lines: &'a SourceLines<'a>,
    blocks: Vec<Block>,
    ranges: Vec<(usize, usize)>,
}

impl From<BlockRanges<'_>> for Vec<PositionedBlock> {
    fn from(input: BlockRanges<'_>) -> Self {
        let mut positioned = Self::with_capacity(input.blocks.len());
        for (block, (start, end)) in input.blocks.into_iter().zip(input.ranges) {
            positioned.push(PositionedBlock {
                start,
                end,
                start_line: input.lines.offset_to_line(start),
                end_line: input.lines.offset_to_line(end.saturating_sub(1)) + 1,
                source: input
                    .lines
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

struct TextEvent;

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
        if !frames.inside_link_or_code() {
            AnchorCandidate { start, end }.extract(lines, block_anchors);
        }
        frames.push_inline(Inline::Text(text.to_string()));
        Self
    }
}

struct ClosedTag;

impl
    From<(
        TagEnd,
        usize,
        &mut FrameStack,
        &SourceLines<'_>,
        &mut LinkRecorder,
        &mut Vec<Heading>,
    )> for ClosedTag
{
    fn from(
        (tag, end, frames, lines, links, headings): (
            TagEnd,
            usize,
            &mut FrameStack,
            &SourceLines<'_>,
            &mut LinkRecorder,
            &mut Vec<Heading>,
        ),
    ) -> Self {
        match tag {
            TagEnd::Paragraph
            | TagEnd::Heading(_)
            | TagEnd::BlockQuote(_)
            | TagEnd::List(_)
            | TagEnd::Item
            | TagEnd::CodeBlock
            | TagEnd::HtmlBlock => {
                let _ = ClosedBlockTag::from((tag, end, frames, lines, headings));
            }
            TagEnd::Emphasis
            | TagEnd::Strong
            | TagEnd::Strikethrough
            | TagEnd::Link
            | TagEnd::Image => {
                let _ = ClosedInlineTag::from((tag, frames, lines, links));
            }
            TagEnd::Table | TagEnd::TableHead | TagEnd::TableRow | TagEnd::TableCell => {
                let _ = ClosedTableTag::from((tag, frames));
            }
            _ => {
                frames.frames.pop();
            }
        }
        Self
    }
}

struct ClosedBlockTag;

impl
    From<(
        TagEnd,
        usize,
        &mut FrameStack,
        &SourceLines<'_>,
        &mut Vec<Heading>,
    )> for ClosedBlockTag
{
    fn from(
        (tag, end, frames, lines, headings): (
            TagEnd,
            usize,
            &mut FrameStack,
            &SourceLines<'_>,
            &mut Vec<Heading>,
        ),
    ) -> Self {
        match tag {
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
                    let text = Inline::plain_text(&inlines).trim().to_string();
                    if !text.is_empty() {
                        let line = lines.offset_to_line(start);
                        for open in headings.iter_mut().rev() {
                            if open.level < level {
                                break;
                            }
                            if open.end_line == Heading::OPEN_END {
                                open.end_line = line.saturating_sub(1);
                            }
                        }
                        let slug = Heading::slugify(&text);
                        headings.push(Heading {
                            level,
                            text,
                            slug,
                            line,
                            end_line: Heading::OPEN_END,
                            start,
                            end,
                        });
                    }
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
        Self
    }
}

struct ClosedInlineTag;

impl From<(TagEnd, &mut FrameStack, &SourceLines<'_>, &mut LinkRecorder)> for ClosedInlineTag {
    fn from(
        (tag, frames, lines, links): (TagEnd, &mut FrameStack, &SourceLines<'_>, &mut LinkRecorder),
    ) -> Self {
        match tag {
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
            TagEnd::Link | TagEnd::Image => match frames.frames.pop() {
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
                            let inline =
                                links.finish_wiki(lines, &href, has_pothole, span, inlines);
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
            },
            _ => {}
        }
        Self
    }
}

struct ClosedTableTag;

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
        Self
    }
}
