use pulldown_cmark::{Event, LinkType, Parser, Tag, TagEnd};

use crate::Parser as MarkdownParser;

use super::{InlineSpanKind, InlineSpanNode};

pub(super) struct SyntaxParser<'a> {
    source: &'a str,
}

impl<'a> SyntaxParser<'a> {
    pub(super) fn new(source: &'a str) -> Self {
        Self { source }
    }

    pub(super) fn parse_nodes(self, heading_level: Option<u8>) -> Vec<InlineSpanNode> {
        let metrics = SourceMetrics(self.source);
        let leaf = InlineLeaf(self.source);
        let char_offsets = metrics.byte_to_char_offsets();
        let total_chars = char_offsets[self.source.len()];
        let heading_prefix = metrics.heading_prefix_bytes(heading_level);
        let mut nodes = SyntaxStack::default();
        let mut opened: Vec<bool> = Vec::new();
        let mut plain_images: Vec<bool> = Vec::new();
        let mut image_depth = 0usize;

        for (event, range) in
            Parser::new_ext(self.source, MarkdownParser::document_options()).into_offset_iter()
        {
            match event {
                Event::Start(tag) => {
                    if let Tag::Image { link_type, .. } = &tag {
                        let is_plain = matches!(
                            link_type,
                            LinkType::Inline
                                | LinkType::Reference
                                | LinkType::Collapsed
                                | LinkType::Shortcut
                        );
                        plain_images.push(is_plain);
                        if is_plain {
                            image_depth += 1;
                        }
                    }
                    if let Some(open) = OpenSyntax::open(self.source, &tag, range.start, range.end)
                    {
                        nodes.stack.push(open);
                        opened.push(true);
                    } else {
                        opened.push(false);
                    }
                }
                Event::End(tag) => {
                    if matches!(tag, TagEnd::Image) && plain_images.pop() == Some(true) {
                        image_depth = image_depth.saturating_sub(1);
                    }
                    if opened.pop() == Some(true)
                        && let Some(open) = nodes.stack.pop()
                    {
                        let open_end = open.end;
                        let node = open.close(self.source, &char_offsets);
                        if image_depth == 0 {
                            nodes.record_child_bounds(open_end);
                        }
                        nodes.push_node(node);
                    }
                }
                Event::Code(_) if image_depth == 0 => {
                    nodes.record_child_bounds(range.end);
                    let node = leaf.code_span(range.start, range.end, &char_offsets);
                    nodes.push_node(node);
                }
                Event::Text(text) if image_depth == 0 => {
                    nodes.record_child_bounds(range.end);
                    if let Some(escape) = leaf.escape(&text, range.start, range.end, &char_offsets)
                    {
                        nodes.push_node(escape);
                    }
                }
                Event::SoftBreak | Event::HardBreak | Event::InlineHtml(_) if image_depth == 0 => {
                    nodes.record_child_bounds(range.end);
                }
                _ => {}
            }
        }
        nodes.finish(self.source, &char_offsets, heading_prefix, total_chars)
    }
}

#[derive(Default)]
struct SyntaxStack {
    stack: Vec<OpenSyntax>,
    roots: Vec<InlineSpanNode>,
}

impl SyntaxStack {
    fn record_child_bounds(&mut self, end: usize) {
        if let Some(top) = self.stack.last_mut()
            && top.kind == InlineSpanKind::Link
            && end <= top.end
        {
            top.suffix_start = Some(top.suffix_start.map_or(end, |prev| prev.max(end)));
        }
    }

    fn push_node(&mut self, node: InlineSpanNode) {
        if let Some(top) = self.stack.last_mut() {
            top.children.push(node);
        } else {
            self.roots.push(node);
        }
    }

    fn finish(
        mut self,
        source: &str,
        char_offsets: &[u32],
        heading_prefix: Option<usize>,
        total_chars: u32,
    ) -> Vec<InlineSpanNode> {
        while let Some(open) = self.stack.pop() {
            let node = open.close(source, char_offsets);
            self.push_node(node);
        }
        if let Some(prefix_bytes) = heading_prefix {
            let prefix_chars = char_offsets[prefix_bytes];
            let children = InlineLeaf::fill_gaps(self.roots, prefix_chars, total_chars);
            return vec![InlineSpanNode::Syntax {
                kind: InlineSpanKind::BlockMarker,
                start: 0,
                prefix_end: prefix_chars,
                suffix_start: total_chars,
                end: total_chars,
                children,
            }];
        }
        InlineLeaf::fill_gaps(self.roots, 0, total_chars)
    }
}

struct OpenSyntax {
    kind: InlineSpanKind,
    start: usize,
    end: usize,
    prefix_end: Option<usize>,
    suffix_start: Option<usize>,
    children: Vec<InlineSpanNode>,
}

impl OpenSyntax {
    fn open(source: &str, tag: &Tag<'_>, start: usize, end: usize) -> Option<Self> {
        let slice = source.get(start..end)?;
        match tag {
            Tag::Strong => Some(Self {
                kind: InlineSpanKind::Strong,
                start,
                end,
                prefix_end: Some((start + 2).min(end)),
                suffix_start: Some(end.saturating_sub(2).max(start)),
                children: Vec::new(),
            }),
            Tag::Emphasis => Some(Self {
                kind: InlineSpanKind::Emph,
                start,
                end,
                prefix_end: Some((start + 1).min(end)),
                suffix_start: Some(end.saturating_sub(1).max(start)),
                children: Vec::new(),
            }),
            Tag::Strikethrough => {
                let delim = if slice.starts_with("~~") && slice.ends_with("~~") {
                    2
                } else {
                    1
                };
                Some(Self {
                    kind: InlineSpanKind::Strike,
                    start,
                    end,
                    prefix_end: Some((start + delim).min(end)),
                    suffix_start: Some(end.saturating_sub(delim).max(start)),
                    children: Vec::new(),
                })
            }
            Tag::Link { link_type, .. } | Tag::Image { link_type, .. } => LinkSyntaxOpen {
                link_type: *link_type,
                is_image: matches!(tag, Tag::Image { .. }),
                start,
                end,
            }
            .open(source),
            _ => None,
        }
    }

    fn close(self, source: &str, char_offsets: &[u32]) -> InlineSpanNode {
        let prefix_end_byte = self
            .prefix_end
            .unwrap_or(self.start)
            .clamp(self.start, self.end);
        let suffix_start_byte = match self.suffix_start {
            Some(byte) => byte.clamp(prefix_end_byte, self.end),
            None => LinkLabelScan(source)
                .find_end(prefix_end_byte, self.end)
                .clamp(prefix_end_byte, self.end),
        };
        let start = char_offsets[self.start];
        let prefix_end = char_offsets[prefix_end_byte];
        let suffix_start = char_offsets[suffix_start_byte];
        let end = char_offsets[self.end];
        let children = InlineLeaf::fill_gaps(self.children, prefix_end, suffix_start);
        InlineSpanNode::Syntax {
            kind: self.kind,
            start,
            prefix_end,
            suffix_start,
            end,
            children,
        }
    }
}

struct LinkSyntaxOpen {
    link_type: LinkType,
    is_image: bool,
    start: usize,
    end: usize,
}

impl LinkSyntaxOpen {
    fn open(self, source: &str) -> Option<OpenSyntax> {
        match self.link_type {
            LinkType::WikiLink { has_pothole } => {
                let open_len = if self.is_image { 3 } else { 2 };
                let suffix_start = self.end.saturating_sub(2).max(self.start + open_len);
                let prefix_end = if has_pothole {
                    source
                        .get(self.start + open_len..suffix_start)
                        .and_then(|s| s.find('|'))
                        .map(|pipe| self.start + open_len + pipe + 1)
                        .unwrap_or(self.start + open_len)
                } else {
                    self.start + open_len
                };
                Some(OpenSyntax {
                    kind: InlineSpanKind::WikiLink,
                    start: self.start,
                    end: self.end,
                    prefix_end: Some(prefix_end),
                    suffix_start: Some(suffix_start),
                    children: Vec::new(),
                })
            }
            LinkType::Inline | LinkType::Reference | LinkType::Collapsed | LinkType::Shortcut => {
                let open_len = if self.is_image { 2 } else { 1 };
                let prefix_end = (self.start + open_len).min(self.end);
                Some(OpenSyntax {
                    kind: InlineSpanKind::Link,
                    start: self.start,
                    end: self.end,
                    prefix_end: Some(prefix_end),
                    suffix_start: None,
                    children: Vec::new(),
                })
            }
            _ => None,
        }
    }
}

struct LinkLabelScan<'a>(&'a str);

impl LinkLabelScan<'_> {
    fn find_end(self, prefix_end: usize, end: usize) -> usize {
        let bytes = self.0.as_bytes();
        let mut index = prefix_end;
        let mut depth = 0usize;
        while index < end {
            match bytes[index] {
                b'\\' if index + 1 < end => {
                    let next_len = self
                        .0
                        .get(index + 1..end)
                        .and_then(|s| s.chars().next())
                        .map_or(1, char::len_utf8);
                    index += 1 + next_len;
                    continue;
                }
                b'`' => {
                    let run = bytes[index..end].iter().take_while(|&&b| b == b'`').count();
                    let mut scan = index + run;
                    let mut closed = None;
                    while scan < end {
                        if bytes[scan] == b'`' {
                            let close = bytes[scan..end].iter().take_while(|&&b| b == b'`').count();
                            if close == run {
                                closed = Some(scan + close);
                                break;
                            }
                            scan += close;
                            continue;
                        }
                        scan += 1;
                    }
                    index = closed.unwrap_or(index + run);
                    continue;
                }
                b'[' => depth += 1,
                b']' => {
                    if depth == 0 {
                        return index;
                    }
                    depth -= 1;
                }
                _ => {}
            }
            index += 1;
        }
        end
    }
}

#[derive(Clone, Copy)]
struct InlineLeaf<'a>(&'a str);

impl InlineLeaf<'_> {
    fn code_span(self, start: usize, end: usize, char_offsets: &[u32]) -> InlineSpanNode {
        let slice = self.0.get(start..end).unwrap_or_default();
        let run = slice.bytes().take_while(|byte| *byte == b'`').count();
        let prefix_byte = (start + run).min(end);
        let suffix_byte = end.saturating_sub(run).max(prefix_byte);
        let start_c = char_offsets[start];
        let prefix_c = char_offsets[prefix_byte];
        let suffix_c = char_offsets[suffix_byte];
        let end_c = char_offsets[end];
        InlineSpanNode::Syntax {
            kind: InlineSpanKind::Code,
            start: start_c,
            prefix_end: prefix_c,
            suffix_start: suffix_c,
            end: end_c,
            children: vec![InlineSpanNode::Text {
                start: prefix_c,
                end: suffix_c,
            }],
        }
    }

    fn escape(
        self,
        text: &str,
        start: usize,
        end: usize,
        char_offsets: &[u32],
    ) -> Option<InlineSpanNode> {
        let bytes = self.0.as_bytes();
        if text.is_empty() || start >= end || start == 0 {
            return None;
        }
        let escaped = *bytes.get(start)?;
        if !escaped.is_ascii_punctuation() || bytes[start - 1] != b'\\' {
            return None;
        }
        let mut slashes = 0usize;
        let mut cursor = start;
        while cursor > 0 && bytes[cursor - 1] == b'\\' {
            slashes += 1;
            cursor -= 1;
        }
        if slashes.is_multiple_of(2) {
            return None;
        }
        let start_c = char_offsets[start - 1];
        let prefix_c = char_offsets[start];
        let end_c = char_offsets[start + 1];
        Some(InlineSpanNode::Syntax {
            kind: InlineSpanKind::Escape,
            start: start_c,
            prefix_end: prefix_c,
            suffix_start: end_c,
            end: end_c,
            children: vec![InlineSpanNode::Text {
                start: prefix_c,
                end: end_c,
            }],
        })
    }

    fn fill_gaps(children: Vec<InlineSpanNode>, start: u32, end: u32) -> Vec<InlineSpanNode> {
        let mut nodes = Vec::new();
        let mut cursor = start;
        for child in children {
            let child_start = child.start();
            let child_end = child.end();
            if child_start < cursor || child_end > end {
                continue;
            }
            if cursor < child_start {
                nodes.push(InlineSpanNode::Text {
                    start: cursor,
                    end: child_start,
                });
            }
            cursor = child_end;
            nodes.push(child);
        }
        if cursor < end {
            nodes.push(InlineSpanNode::Text { start: cursor, end });
        }
        nodes
    }
}

#[derive(Clone, Copy)]
struct SourceMetrics<'a>(&'a str);

impl SourceMetrics<'_> {
    fn heading_prefix_bytes(self, heading_level: Option<u8>) -> Option<usize> {
        let level = heading_level? as usize;
        if !(1..=6).contains(&level) {
            return None;
        }
        let bytes = self.0.as_bytes();
        if bytes.len() <= level || !bytes[..level].iter().all(|byte| *byte == b'#') {
            return None;
        }
        let rest = self.0.get(level..)?;
        let first = rest.chars().next()?;
        if !first.is_whitespace() {
            return None;
        }
        Some(level + first.len_utf8())
    }

    fn byte_to_char_offsets(self) -> Vec<u32> {
        let mut offsets = vec![0u32; self.0.len() + 1];
        let mut count = 0u32;
        for (byte_index, character) in self.0.char_indices() {
            offsets[byte_index] = count;
            let len = character.len_utf8();
            for slot in &mut offsets[byte_index + 1..byte_index + len] {
                *slot = count;
            }
            count += 1;
        }
        offsets[self.0.len()] = count;
        offsets
    }
}
