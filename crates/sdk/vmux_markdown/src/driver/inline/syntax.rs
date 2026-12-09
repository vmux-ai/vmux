use pulldown_cmark::{LinkType, Tag};

use super::{InlineSource, InlineSpanKind, InlineSpanNode, OpenSyntax};

impl InlineSource<'_> {
    pub(super) fn open_syntax(
        &self,
        tag: &Tag<'_>,
        start: usize,
        end: usize,
    ) -> Option<OpenSyntax> {
        let slice = self.source.get(start..end)?;
        match tag {
            Tag::Strong => Some(OpenSyntax {
                kind: InlineSpanKind::Strong,
                start,
                end,
                prefix_end: Some((start + 2).min(end)),
                suffix_start: Some(end.saturating_sub(2).max(start)),
                children: Vec::new(),
            }),
            Tag::Emphasis => Some(OpenSyntax {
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
                Some(OpenSyntax {
                    kind: InlineSpanKind::Strike,
                    start,
                    end,
                    prefix_end: Some((start + delim).min(end)),
                    suffix_start: Some(end.saturating_sub(delim).max(start)),
                    children: Vec::new(),
                })
            }
            Tag::Link { link_type, .. } | Tag::Image { link_type, .. } => {
                let is_image = matches!(tag, Tag::Image { .. });
                match link_type {
                    LinkType::WikiLink { has_pothole } => {
                        let open_len = if is_image { 3 } else { 2 };
                        let suffix_start = end.saturating_sub(2).max(start + open_len);
                        let prefix_end = if *has_pothole {
                            self.source
                                .get(start + open_len..suffix_start)
                                .and_then(|s| s.find('|'))
                                .map(|pipe| start + open_len + pipe + 1)
                                .unwrap_or(start + open_len)
                        } else {
                            start + open_len
                        };
                        Some(OpenSyntax {
                            kind: InlineSpanKind::WikiLink,
                            start,
                            end,
                            prefix_end: Some(prefix_end),
                            suffix_start: Some(suffix_start),
                            children: Vec::new(),
                        })
                    }
                    LinkType::Inline
                    | LinkType::Reference
                    | LinkType::Collapsed
                    | LinkType::Shortcut => {
                        let open_len = if is_image { 2 } else { 1 };
                        let prefix_end = (start + open_len).min(end);
                        Some(OpenSyntax {
                            kind: InlineSpanKind::Link,
                            start,
                            end,
                            prefix_end: Some(prefix_end),
                            suffix_start: None,
                            children: Vec::new(),
                        })
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    pub(super) fn close_syntax(&self, open: OpenSyntax, char_offsets: &[u32]) -> InlineSpanNode {
        let prefix_end_byte = open
            .prefix_end
            .unwrap_or(open.start)
            .clamp(open.start, open.end);
        let suffix_start_byte = match open.suffix_start {
            Some(byte) => byte.clamp(prefix_end_byte, open.end),
            None => self
                .link_label_end(open.start, prefix_end_byte, open.end)
                .clamp(prefix_end_byte, open.end),
        };
        let start = char_offsets[open.start];
        let prefix_end = char_offsets[prefix_end_byte];
        let suffix_start = char_offsets[suffix_start_byte];
        let end = char_offsets[open.end];
        let children = Self::fill_gaps(open.children, prefix_end, suffix_start);
        InlineSpanNode::Syntax {
            kind: open.kind,
            start,
            prefix_end,
            suffix_start,
            end,
            children,
        }
    }

    fn link_label_end(&self, _start: usize, prefix_end: usize, end: usize) -> usize {
        let bytes = self.source.as_bytes();
        let mut index = prefix_end;
        let mut depth = 0usize;
        while index < end {
            match bytes[index] {
                b'\\' if index + 1 < end => {
                    let next_len = self
                        .source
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

    pub(super) fn code_span_node(
        &self,
        start: usize,
        end: usize,
        char_offsets: &[u32],
    ) -> InlineSpanNode {
        let slice = self.source.get(start..end).unwrap_or_default();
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

    pub(super) fn escape_node(
        &self,
        text: &str,
        start: usize,
        end: usize,
        char_offsets: &[u32],
    ) -> Option<InlineSpanNode> {
        let bytes = self.source.as_bytes();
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

    pub(super) fn record_child_bounds(&self, stack: &mut [OpenSyntax], _start: usize, end: usize) {
        if let Some(top) = stack.last_mut()
            && top.kind == InlineSpanKind::Link
            && end <= top.end
        {
            top.suffix_start = Some(top.suffix_start.map_or(end, |prev| prev.max(end)));
        }
    }

    pub(super) fn push_node(
        stack: &mut [OpenSyntax],
        roots: &mut Vec<InlineSpanNode>,
        node: InlineSpanNode,
    ) {
        if let Some(top) = stack.last_mut() {
            top.children.push(node);
        } else {
            roots.push(node);
        }
    }

    pub(super) fn fill_gaps(
        children: Vec<InlineSpanNode>,
        start: u32,
        end: u32,
    ) -> Vec<InlineSpanNode> {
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

    pub(super) fn heading_prefix_bytes(source: &str, heading_level: Option<u8>) -> Option<usize> {
        let level = heading_level? as usize;
        if !(1..=6).contains(&level) {
            return None;
        }
        let bytes = source.as_bytes();
        if bytes.len() <= level || !bytes[..level].iter().all(|byte| *byte == b'#') {
            return None;
        }
        let rest = source.get(level..)?;
        let first = rest.chars().next()?;
        if !first.is_whitespace() {
            return None;
        }
        Some(level + first.len_utf8())
    }

    pub(super) fn byte_to_char_offsets(source: &str) -> Vec<u32> {
        let mut offsets = vec![0u32; source.len() + 1];
        let mut count = 0u32;
        for (byte_index, character) in source.char_indices() {
            offsets[byte_index] = count;
            let len = character.len_utf8();
            for slot in &mut offsets[byte_index + 1..byte_index + len] {
                *slot = count;
            }
            count += 1;
        }
        offsets[source.len()] = count;
        offsets
    }
}
