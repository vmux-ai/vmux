use pulldown_cmark::{Event, LinkType};

use super::builder::{DocumentBuilder, DocumentBuilderMut, Frame};
use super::{BlockAnchor, DocumentLink, Inline, LinkSyntax, MarkdownDocument};

impl DocumentBuilderMut<'_, '_> {
    pub(super) fn track_link_child_end(self, end: usize, event: &Event<'_>) {
        if matches!(event, Event::Start(_) | Event::End(_)) {
            return;
        }
        for frame in self.0.stack.iter_mut().rev() {
            match frame {
                Frame::Link { last_child_end, .. } | Frame::Image { last_child_end, .. } => {
                    *last_child_end = (*last_child_end).max(end);
                    break;
                }
                _ => {}
            }
        }
    }

    pub(super) fn extract_block_anchor(self, start: usize, end: usize) {
        if start >= end || end > self.0.source.len() {
            return;
        }
        let line = MarkdownDocument::offset_to_line(self.0.line_starts, end.saturating_sub(1));
        let line_start = self.0.line_starts.get(line as usize).copied().unwrap_or(0);
        let line_end = self
            .0
            .line_starts
            .get(line as usize + 1)
            .copied()
            .unwrap_or(self.0.source.len());
        let line_slice = self
            .0
            .source
            .get(line_start..line_end)
            .unwrap_or_default()
            .trim_end_matches(['\r', '\n']);
        let line_trimmed = line_slice.trim_end();
        let line_trimmed_end = line_start + line_trimmed.len();
        if end < line_trimmed_end {
            return;
        }
        let text_end = end.min(line_trimmed_end);
        let seg_start = start.max(line_start);
        if seg_start >= text_end {
            return;
        }
        let Some(segment) = self.0.source.get(seg_start..text_end) else {
            return;
        };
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
        let caret_pos = seg_start + before.len();
        let preceded_by_space = self
            .0
            .source
            .get(line_start..caret_pos)
            .unwrap_or_default()
            .chars()
            .next_back()
            .is_some_and(char::is_whitespace);
        if !preceded_by_space {
            return;
        }
        if self
            .0
            .block_anchors
            .iter()
            .any(|anchor| anchor.line == line && anchor.id.eq_ignore_ascii_case(candidate))
        {
            return;
        }
        self.0.block_anchors.push(BlockAnchor {
            id: candidate.to_string(),
            line,
            start: caret_pos,
            end: text_end,
        });
    }

    pub(super) fn start_link(
        self,
        link_type: LinkType,
        dest_url: String,
        ref_id: String,
        embed: bool,
        start: usize,
        end: usize,
    ) {
        if embed && !matches!(link_type, LinkType::WikiLink { .. }) {
            self.0.stack.push(Frame::Image {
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
        self.0.stack.push(Frame::Link {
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

    pub(super) fn end_link_or_image(self) {
        match self.0.stack.pop() {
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
                DocumentBuilderMut(&mut *self.0).advance_parent_link_end(end);
                DocumentBuilderMut(self.0).finish_link(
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
                DocumentBuilderMut(&mut *self.0).advance_parent_link_end(end);
                if DocumentLink::is_internal_markdown_href(&src, true) {
                    DocumentBuilderMut(&mut *self.0).record_markdown_link(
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
                DocumentBuilderMut(self.0).push_inline(Inline::Image { src, alt });
            }
            _ => {}
        }
    }

    fn advance_parent_link_end(self, child_end: usize) {
        for frame in self.0.stack.iter_mut().rev() {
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
        self,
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
                let line = MarkdownDocument::offset_to_line(self.0.line_starts, start);
                let preview = MarkdownDocument::line_text(self.0.source, self.0.line_starts, line)
                    .trim()
                    .chars()
                    .take(240)
                    .collect();
                self.0.links.push(DocumentLink {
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
                DocumentBuilderMut(self.0).push_inline(Inline::WikiLink {
                    target,
                    inlines,
                    embed,
                });
            }
            LinkSyntax::Markdown => {
                let label_text = Inline::plain_text(&inlines);
                let label = (!label_text.trim().is_empty()).then_some(label_text);
                DocumentBuilderMut(&mut *self.0).record_markdown_link(
                    &href,
                    &ref_id,
                    label,
                    embed,
                    start,
                    end,
                    last_child_end,
                    link_type,
                );
                DocumentBuilderMut(self.0).push_inline(Inline::Link { href, inlines });
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn record_markdown_link(
        self,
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
                DocumentBuilder::find_inline_destination(self.0.source, start, end, last_child_end)
                    .unwrap_or((0, 0))
            }
            LinkType::Reference | LinkType::Collapsed | LinkType::Shortcut => {
                let key = ref_id.trim().to_ascii_lowercase();
                self.0
                    .ref_defs
                    .get(&key)
                    .map(|range| (range.start, range.end))
                    .unwrap_or((0, 0))
            }
            _ => (0, 0),
        };
        let (note, anchor) = DocumentLink::split_target(href);
        let line = MarkdownDocument::offset_to_line(self.0.line_starts, start);
        let preview = MarkdownDocument::line_text(self.0.source, self.0.line_starts, line)
            .trim()
            .chars()
            .take(240)
            .collect();
        self.0.links.push(DocumentLink {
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
}

impl DocumentBuilder<'_> {
    pub(super) fn find_reference_destination(
        source: &str,
        start: usize,
        end: usize,
    ) -> Option<(usize, usize)> {
        if start >= end || end > source.len() {
            return None;
        }
        let slice = source.get(start..end)?;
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
        let tail = source.get(search_from..end)?;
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
}
