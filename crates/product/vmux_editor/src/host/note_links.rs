use std::path::PathBuf;

use vmux_contract::event::{NoteBlock, NoteBlockKind, NoteInline, NoteLinkTarget};
use vmux_markdown::DocumentLink;

pub(crate) struct NoteBlockLinkCollector<'a>(pub(crate) &'a [NoteBlock]);

impl From<NoteBlockLinkCollector<'_>> for Vec<(bool, String)> {
    fn from(collector: NoteBlockLinkCollector<'_>) -> Self {
        let mut links = Vec::new();
        let mut block_stack: Vec<&NoteBlockKind> =
            collector.0.iter().rev().map(|b| &b.block).collect();
        let mut inline_stack: Vec<&NoteInline> = Vec::new();
        while let Some(block) = block_stack.pop() {
            match block {
                NoteBlockKind::Heading { inlines, .. } | NoteBlockKind::Paragraph { inlines } => {
                    inline_stack.extend(inlines.iter().rev());
                }
                NoteBlockKind::List { items, .. } => {
                    for item in items.iter().rev() {
                        block_stack.extend(item.blocks.iter().rev());
                    }
                }
                NoteBlockKind::BlockQuote { blocks } => {
                    block_stack.extend(blocks.iter().rev());
                }
                NoteBlockKind::Table { header, rows, .. } => {
                    for row in rows.iter().rev() {
                        for cell in row.iter().rev() {
                            inline_stack.extend(cell.iter().rev());
                        }
                    }
                    for cell in header.iter().rev() {
                        inline_stack.extend(cell.iter().rev());
                    }
                }
                NoteBlockKind::CodeBlock { .. }
                | NoteBlockKind::ThematicBreak
                | NoteBlockKind::Html { .. } => {}
            }
            while let Some(inline) = inline_stack.pop() {
                match inline {
                    NoteInline::Strong(children)
                    | NoteInline::Emph(children)
                    | NoteInline::Strike(children) => inline_stack.extend(children.iter().rev()),
                    NoteInline::Link {
                        href,
                        inlines: children,
                        knowledge,
                    } => {
                        if let Some(target) = knowledge {
                            links.push((true, target.target.clone()));
                        } else if DocumentLink::try_from((href.as_str(), false)).is_ok() {
                            links.push((false, href.clone()));
                        }
                        inline_stack.extend(children.iter().rev());
                    }
                    NoteInline::Text(_)
                    | NoteInline::Code(_)
                    | NoteInline::Image { .. }
                    | NoteInline::SoftBreak
                    | NoteInline::HardBreak => {}
                }
            }
        }
        links
    }
}

pub(crate) struct NoteBlockLinkApplier<'a>(
    pub(crate) &'a mut [NoteBlock],
    pub(crate) &'a [(PathBuf, String, Option<u32>, bool)],
);

impl From<NoteBlockLinkApplier<'_>> for () {
    fn from(applier: NoteBlockLinkApplier<'_>) -> Self {
        let mut iter = applier.1.iter();
        let mut block_stack: Vec<&mut NoteBlockKind> =
            applier.0.iter_mut().rev().map(|b| &mut b.block).collect();
        let mut inline_stack: Vec<&mut NoteInline> = Vec::new();
        while let Some(block) = block_stack.pop() {
            match block {
                NoteBlockKind::Heading { inlines, .. } | NoteBlockKind::Paragraph { inlines } => {
                    inline_stack.extend(inlines.iter_mut().rev());
                }
                NoteBlockKind::List { items, .. } => {
                    for item in items.iter_mut().rev() {
                        block_stack.extend(item.blocks.iter_mut().rev());
                    }
                }
                NoteBlockKind::BlockQuote { blocks } => {
                    block_stack.extend(blocks.iter_mut().rev());
                }
                NoteBlockKind::Table { header, rows, .. } => {
                    for row in rows.iter_mut().rev() {
                        for cell in row.iter_mut().rev() {
                            inline_stack.extend(cell.iter_mut().rev());
                        }
                    }
                    for cell in header.iter_mut().rev() {
                        inline_stack.extend(cell.iter_mut().rev());
                    }
                }
                NoteBlockKind::CodeBlock { .. }
                | NoteBlockKind::ThematicBreak
                | NoteBlockKind::Html { .. } => {}
            }
            while let Some(inline) = inline_stack.pop() {
                match inline {
                    NoteInline::Strong(children)
                    | NoteInline::Emph(children)
                    | NoteInline::Strike(children) => {
                        inline_stack.extend(children.iter_mut().rev());
                    }
                    NoteInline::Link {
                        href,
                        inlines: children,
                        knowledge,
                    } => {
                        if let Some(target) = knowledge.as_mut() {
                            if let Some((path, title, line, exists)) = iter.next() {
                                target.path = path.to_string_lossy().into_owned();
                                target.line = *line;
                                target.exists = *exists;
                                if children.is_empty() && !title.is_empty() {
                                    children.push(NoteInline::Text(title.clone()));
                                }
                            }
                        } else if DocumentLink::try_from((href.as_str(), false)).is_ok()
                            && let Some((path, _, line, exists)) = iter.next()
                        {
                            *knowledge = Some(NoteLinkTarget {
                                target: href.clone(),
                                path: path.to_string_lossy().into_owned(),
                                line: *line,
                                exists: *exists,
                                embed: false,
                            });
                        }
                        inline_stack.extend(children.iter_mut().rev());
                    }
                    NoteInline::Text(_)
                    | NoteInline::Code(_)
                    | NoteInline::Image { .. }
                    | NoteInline::SoftBreak
                    | NoteInline::HardBreak => {}
                }
            }
        }
    }
}
