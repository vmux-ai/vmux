use std::fmt::Write;

use pulldown_cmark::{Event, Options, Parser, TagEnd};

use crate::frontmatter::FrontmatterMetadata;

use super::frames::{ClosedTableTag, Frame, FrameStack, TextEvent};
use super::lines::SourceLines;
use super::links::LinkRecorder;
use super::{
    Block, CodeBlock, Document, DocumentLink, Heading, Inline, LinkSyntax, ListItem,
    PositionedBlock,
};

pub(super) struct DocumentBuilder<'a> {
    pub(super) source: &'a str,
    pub(super) options: Options,
}

impl From<DocumentBuilder<'_>> for Document {
    fn from(builder: DocumentBuilder<'_>) -> Self {
        let frontmatter = FrontmatterMetadata::from(builder.source);
        let body = builder.source.get(frontmatter.body_offset..).unwrap_or("");
        let lines = SourceLines::from(builder.source);
        let parser = Parser::new_ext(body, builder.options).into_offset_iter();
        let mut links = LinkRecorder::from((builder.source, frontmatter.body_offset, &parser));
        let mut frames = FrameStack::default();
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
            if !matches!(event, Event::Start(_) | Event::End(_)) {
                for frame in frames.frames.iter_mut().rev() {
                    if let Frame::Link { span, .. } | Frame::Image { span, .. } = frame {
                        span.last_child_end = span.last_child_end.max(end);
                        break;
                    }
                }
            }
            match event {
                Event::Start(tag) => {
                    let line = lines
                        .starts
                        .binary_search(&start)
                        .unwrap_or_else(|i| i.saturating_sub(1))
                        as u32;
                    frames.frames.push(Frame::from((tag, line, start, end)));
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
                Event::Code(code) => frames.extend([Inline::Code(code.to_string())]),
                Event::SoftBreak => frames.extend([Inline::SoftBreak]),
                Event::HardBreak => frames.extend([Inline::HardBreak]),
                Event::Rule => frames.extend([Block::ThematicBreak]),
                Event::TaskListMarker(checked) => {
                    if let Some(Frame::Item { task, .. }) = frames.frames.last_mut() {
                        *task = Some(checked);
                    }
                }
                Event::Html(raw) => {
                    if let Some(Frame::Html(buffer)) = frames.frames.last_mut() {
                        buffer.push_str(&raw);
                    } else {
                        frames.extend([Block::Html { raw: raw.into() }]);
                    }
                }
                Event::InlineHtml(raw) => frames.extend([Inline::Text(raw.to_string())]),
                Event::FootnoteReference(label) => {
                    frames.extend([Inline::Text(format!("[^{label}]"))]);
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
            let start_line = input
                .lines
                .starts
                .binary_search(&start)
                .unwrap_or_else(|i| i.saturating_sub(1)) as u32;
            let end_byte = end.saturating_sub(1);
            let end_line = input
                .lines
                .starts
                .binary_search(&end_byte)
                .unwrap_or_else(|i| i.saturating_sub(1)) as u32
                + 1;
            positioned.push(PositionedBlock {
                start,
                end,
                start_line,
                end_line,
                source: input
                    .lines
                    .source
                    .get(start..end)
                    .unwrap_or_default()
                    .to_string(),
                block,
            });
        }
        positioned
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
                    frames.extend([Block::Paragraph { inlines }]);
                }
            }
            TagEnd::Heading(_) => {
                if let Some(Frame::Heading {
                    level,
                    start,
                    inlines,
                }) = frames.frames.pop()
                {
                    let mut raw_text = String::new();
                    for inline in &inlines {
                        let _ = write!(raw_text, "{inline}");
                    }
                    let text = raw_text.trim().to_string();
                    if !text.is_empty() {
                        let line = lines
                            .starts
                            .binary_search(&start)
                            .unwrap_or_else(|i| i.saturating_sub(1))
                            as u32;
                        for open in headings.iter_mut().rev() {
                            if open.level < level {
                                break;
                            }
                            if open.end_line == Heading::OPEN_END {
                                open.end_line = line.saturating_sub(1);
                            }
                        }
                        let slug = Heading::from(text.as_str()).slug;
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
                    frames.extend([Block::Heading { level, inlines }]);
                }
            }
            TagEnd::BlockQuote(_) => {
                if let Some(Frame::Quote(blocks)) = frames.frames.pop() {
                    frames.extend([Block::BlockQuote { blocks }]);
                }
            }
            TagEnd::List(_) => {
                if let Some(Frame::List {
                    ordered,
                    start,
                    items,
                }) = frames.frames.pop()
                {
                    frames.extend([Block::List {
                        ordered,
                        start,
                        items,
                    }]);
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
                    frames.extend([Block::CodeBlock(CodeBlock { lang, code })]);
                }
            }
            TagEnd::HtmlBlock => {
                if let Some(Frame::Html(raw)) = frames.frames.pop() {
                    frames.extend([Block::Html { raw }]);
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
            TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough => {
                match frames.frames.pop() {
                    Some(Frame::Emphasis(inlines)) => frames.extend([Inline::Emphasis(inlines)]),
                    Some(Frame::Strong(inlines)) => frames.extend([Inline::Strong(inlines)]),
                    Some(Frame::Strikethrough(inlines)) => {
                        frames.extend([Inline::Strikethrough(inlines)]);
                    }
                    _ => {}
                }
            }
            TagEnd::Link | TagEnd::Image => {
                let popped = frames.frames.pop();
                if let Some(Frame::Link { span, .. } | Frame::Image { span, .. }) = &popped {
                    for frame in frames.frames.iter_mut().rev() {
                        if let Frame::Link { span: parent, .. }
                        | Frame::Image { span: parent, .. } = frame
                        {
                            parent.last_child_end = parent.last_child_end.max(span.end);
                            break;
                        }
                    }
                }
                match popped {
                    Some(Frame::Link {
                        syntax,
                        href,
                        ref_id,
                        has_pothole,
                        span,
                        inlines,
                    }) => match syntax {
                        LinkSyntax::Wiki => {
                            let embed = span.embed;
                            let link = DocumentLink::from((
                                lines,
                                href.as_str(),
                                has_pothole,
                                span,
                                inlines.as_slice(),
                            ));
                            let target = link.raw_target.clone();
                            links.links.push(link);
                            frames.extend([Inline::WikiLink {
                                target,
                                inlines,
                                embed,
                            }]);
                        }
                        LinkSyntax::Markdown => {
                            let mut text = String::new();
                            for inline in &inlines {
                                let _ = write!(text, "{inline}");
                            }
                            let label = (!text.trim().is_empty()).then_some(text);
                            links.links.push(DocumentLink::from((
                                &*links,
                                lines,
                                href.as_str(),
                                ref_id.as_str(),
                                label,
                                span,
                            )));
                            frames.extend([Inline::Link { href, inlines }]);
                        }
                    },
                    Some(Frame::Image {
                        src,
                        ref_id,
                        alt,
                        span,
                    }) => {
                        if DocumentLink::try_from((src.as_str(), true)).is_ok() {
                            links.links.push(DocumentLink::from((
                                &*links,
                                lines,
                                src.as_str(),
                                ref_id.as_str(),
                                Some(alt.clone()),
                                span,
                            )));
                        }
                        frames.extend([Inline::Image { src, alt }]);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        Self
    }
}
