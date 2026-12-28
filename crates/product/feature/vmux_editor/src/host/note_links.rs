use std::path::PathBuf;

use vmux_contract::event::{NoteBlock, NoteBlockKind, NoteInline, NoteLinkTarget};

pub(crate) struct NoteBlockLinkCollector<'a>(pub(crate) &'a mut Vec<(bool, String)>);

impl NoteBlockLinkCollector<'_> {
    pub(crate) fn collect(blocks: &[NoteBlock]) -> Vec<(bool, String)> {
        let mut links = Vec::new();
        let mut collector = NoteBlockLinkCollector(&mut links);
        for block in blocks {
            collector.visit_block(&block.block);
        }
        links
    }

    fn visit_block(&mut self, block: &NoteBlockKind) {
        match block {
            NoteBlockKind::Heading { inlines, .. } | NoteBlockKind::Paragraph { inlines } => {
                self.visit_inlines(inlines);
            }
            NoteBlockKind::List { items, .. } => {
                for item in items {
                    for child in &item.blocks {
                        self.visit_block(child);
                    }
                }
            }
            NoteBlockKind::BlockQuote { blocks } => {
                for child in blocks {
                    self.visit_block(child);
                }
            }
            NoteBlockKind::Table { header, rows, .. } => {
                for cell in header {
                    self.visit_inlines(cell);
                }
                for row in rows {
                    for cell in row {
                        self.visit_inlines(cell);
                    }
                }
            }
            NoteBlockKind::CodeBlock { .. }
            | NoteBlockKind::ThematicBreak
            | NoteBlockKind::Html { .. } => {}
        }
    }

    fn visit_inlines(&mut self, inlines: &[NoteInline]) {
        for inline in inlines {
            match inline {
                NoteInline::Strong(children)
                | NoteInline::Emph(children)
                | NoteInline::Strike(children) => self.visit_inlines(children),
                NoteInline::Link {
                    href,
                    inlines: children,
                    knowledge,
                } => {
                    self.visit_inlines(children);
                    if let Some(target) = knowledge {
                        self.0.push((true, target.target.clone()));
                    } else if vmux_markdown::DocumentLink::is_internal_markdown_href(href, false) {
                        self.0.push((false, href.clone()));
                    }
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

pub(crate) struct NoteBlockLinkApplier<'a>(pub(crate) &'a mut [NoteBlock]);

impl NoteBlockLinkApplier<'_> {
    pub(crate) fn apply(self, resolved: &[(PathBuf, String, Option<u32>, bool)]) {
        let mut iter = resolved.iter();
        for block in self.0 {
            Self::apply_block(&mut block.block, &mut iter);
        }
    }

    fn apply_block<'a>(
        block: &mut NoteBlockKind,
        iter: &mut std::slice::Iter<'a, (PathBuf, String, Option<u32>, bool)>,
    ) {
        match block {
            NoteBlockKind::Heading { inlines, .. } | NoteBlockKind::Paragraph { inlines } => {
                Self::apply_inlines(inlines, iter);
            }
            NoteBlockKind::List { items, .. } => {
                for item in items {
                    for child in &mut item.blocks {
                        Self::apply_block(child, iter);
                    }
                }
            }
            NoteBlockKind::BlockQuote { blocks } => {
                for child in blocks {
                    Self::apply_block(child, iter);
                }
            }
            NoteBlockKind::Table { header, rows, .. } => {
                for cell in header {
                    Self::apply_inlines(cell, iter);
                }
                for row in rows {
                    for cell in row {
                        Self::apply_inlines(cell, iter);
                    }
                }
            }
            NoteBlockKind::CodeBlock { .. }
            | NoteBlockKind::ThematicBreak
            | NoteBlockKind::Html { .. } => {}
        }
    }

    fn apply_inlines<'a>(
        inlines: &mut [NoteInline],
        iter: &mut std::slice::Iter<'a, (PathBuf, String, Option<u32>, bool)>,
    ) {
        for inline in inlines {
            match inline {
                NoteInline::Strong(children)
                | NoteInline::Emph(children)
                | NoteInline::Strike(children) => Self::apply_inlines(children, iter),
                NoteInline::Link {
                    href,
                    inlines: children,
                    knowledge,
                } => {
                    Self::apply_inlines(children, iter);
                    if let Some(target) = knowledge.as_mut() {
                        if let Some((path, title, line, exists)) = iter.next() {
                            target.path = path.to_string_lossy().into_owned();
                            target.line = *line;
                            target.exists = *exists;
                            if children.is_empty() && !title.is_empty() {
                                children.push(NoteInline::Text(title.clone()));
                            }
                        }
                    } else if vmux_markdown::DocumentLink::is_internal_markdown_href(href, false)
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
