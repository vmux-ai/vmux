use std::collections::HashMap;
use std::ops::Range;

use pulldown_cmark::{LinkType, OffsetIter};

use super::lines::SourceLines;
use super::{DocumentLink, Inline, LinkSyntax};

#[derive(Clone, Copy)]
pub(super) struct ReferenceDestination<'a>(pub(super) &'a str);

impl ReferenceDestination<'_> {
    pub(super) fn collect_defs(
        self,
        body_offset: usize,
        parser: &OffsetIter<'_>,
    ) -> HashMap<String, Range<usize>> {
        let mut defs = HashMap::new();
        for (label, def) in parser.reference_definitions().iter() {
            let start = body_offset + def.span.start;
            let end = body_offset + def.span.end;
            if let Some((dest_start, dest_end)) = self.find(start, end) {
                defs.insert(label.to_ascii_lowercase(), dest_start..dest_end);
            }
        }
        defs
    }

    fn find(self, start: usize, end: usize) -> Option<(usize, usize)> {
        if start >= end || end > self.0.len() {
            return None;
        }
        let slice = self.0.get(start..end)?;
        let colon_rel = slice.find("]:")?;
        let mut cursor = start + colon_rel + 2;
        let bytes = self.0.as_bytes();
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
}

struct InlineDestination<'a>(&'a str);

impl InlineDestination<'_> {
    fn find(self, start: usize, end: usize, last_child_end: usize) -> Option<(usize, usize)> {
        if start >= end || end > self.0.len() {
            return None;
        }
        let search_from = last_child_end.clamp(start, end);
        let tail = self.0.get(search_from..end)?;
        let open_rel = tail.find("](")?;
        let mut cursor = search_from + open_rel + 2;
        let bytes = self.0.as_bytes();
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

pub(super) struct LinkSpan {
    pub(super) link_type: LinkType,
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) last_child_end: usize,
    pub(super) embed: bool,
}

pub(super) struct LinkRecorder {
    ref_defs: HashMap<String, Range<usize>>,
    pub(super) links: Vec<DocumentLink>,
}

impl LinkRecorder {
    pub(super) fn new(ref_defs: HashMap<String, Range<usize>>) -> Self {
        Self {
            ref_defs,
            links: Vec::new(),
        }
    }

    pub(super) fn finish_wiki(
        &mut self,
        lines: &SourceLines<'_>,
        href: &str,
        has_pothole: bool,
        span: LinkSpan,
        inlines: Vec<Inline>,
    ) -> Inline {
        let target = href.trim().to_string();
        let (note, anchor) = DocumentLink::split_target(&target);
        let label = if has_pothole {
            let text = Inline::plain_text(&inlines);
            let trimmed = text.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        } else {
            None
        };
        let line = lines.offset_to_line(span.start);
        let preview = lines.line_text(line).trim().chars().take(240).collect();
        self.links.push(DocumentLink {
            syntax: LinkSyntax::Wiki,
            start: span.start,
            end: span.end,
            destination_start: span.start,
            destination_end: span.end,
            line,
            preview,
            raw_target: target.clone(),
            note,
            anchor,
            label,
            embed: span.embed,
        });
        Inline::WikiLink {
            target,
            inlines,
            embed: span.embed,
        }
    }

    pub(super) fn record_markdown(
        &mut self,
        lines: &SourceLines<'_>,
        href: &str,
        ref_id: &str,
        label: Option<String>,
        span: LinkSpan,
    ) {
        let (destination_start, destination_end) = match span.link_type {
            LinkType::Inline => InlineDestination(lines.source())
                .find(span.start, span.end, span.last_child_end)
                .unwrap_or((0, 0)),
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
        let line = lines.offset_to_line(span.start);
        let preview = lines.line_text(line).trim().chars().take(240).collect();
        self.links.push(DocumentLink {
            syntax: LinkSyntax::Markdown,
            start: span.start,
            end: span.end,
            destination_start,
            destination_end,
            line,
            preview,
            raw_target: href.trim().to_string(),
            note,
            anchor,
            label,
            embed: span.embed,
        });
    }
}
