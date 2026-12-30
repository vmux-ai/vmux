use pulldown_cmark::{Event, LinkType, Parser, Tag, TagEnd};

use crate::Parser as MarkdownParser;

use super::{InlineSpanKind, InlineSpanNode};

pub(super) struct SyntaxParser<'a> {
    pub(super) source: &'a str,
    pub(super) heading_level: Option<u8>,
}

impl From<SyntaxParser<'_>> for Vec<InlineSpanNode> {
    fn from(input: SyntaxParser<'_>) -> Self {
        let char_offsets = Vec::from(SourceMetrics(input.source));
        let total_chars = char_offsets[input.source.len()];
        let (mut stack, mut roots): (Vec<OpenSyntax>, Vec<InlineSpanNode>) =
            (Vec::new(), Vec::new());
        let (mut opened, mut plain_images, mut image_depth) = (Vec::new(), Vec::new(), 0usize);
        let record_bounds = |stack: &mut Vec<OpenSyntax>, end: usize| {
            if let Some(top) = stack.last_mut()
                && top.kind == InlineSpanKind::Link
                && end <= top.end
            {
                top.suffix_start = Some(top.suffix_start.map_or(end, |prev| prev.max(end)));
            }
        };
        let push_node = |stack: &mut Vec<OpenSyntax>, roots: &mut Vec<InlineSpanNode>, node| {
            if let Some(top) = stack.last_mut() {
                top.children.push(node);
            } else {
                roots.push(node);
            }
        };
        for (event, range) in
            Parser::new_ext(input.source, MarkdownParser::DOCUMENT_OPTIONS).into_offset_iter()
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
                        image_depth += usize::from(is_plain);
                    }
                    let ok = OpenSyntax::try_from((input.source, &tag, range.start, range.end))
                        .map(|open| stack.push(open))
                        .is_ok();
                    opened.push(ok);
                }
                Event::End(tag) => {
                    if matches!(tag, TagEnd::Image) && plain_images.pop() == Some(true) {
                        image_depth = image_depth.saturating_sub(1);
                    }
                    if opened.pop() == Some(true)
                        && let Some(open) = stack.pop()
                    {
                        let open_end = open.end;
                        let node = InlineSpanNode::from((open, input.source, &char_offsets[..]));
                        if image_depth == 0 {
                            record_bounds(&mut stack, open_end);
                        }
                        push_node(&mut stack, &mut roots, node);
                    }
                }
                Event::Code(_) if image_depth == 0 => {
                    record_bounds(&mut stack, range.end);
                    let node = InlineSpanNode::from((
                        input.source,
                        range.start,
                        range.end,
                        &char_offsets[..],
                    ));
                    push_node(&mut stack, &mut roots, node);
                }
                Event::Text(text) if image_depth == 0 => {
                    record_bounds(&mut stack, range.end);
                    if let Ok(escape) = InlineSpanNode::try_from((
                        input.source,
                        text.as_ref(),
                        range.start,
                        range.end,
                        &char_offsets[..],
                    )) {
                        push_node(&mut stack, &mut roots, escape);
                    }
                }
                Event::SoftBreak | Event::HardBreak | Event::InlineHtml(_) if image_depth == 0 => {
                    record_bounds(&mut stack, range.end);
                }
                _ => {}
            }
        }
        Self::from(SyntaxStack {
            stack,
            roots,
            source: input.source,
            char_offsets: &char_offsets,
            heading_level: input.heading_level,
            total_chars,
        })
    }
}

struct SourceMetrics<'a>(&'a str);

impl From<SourceMetrics<'_>> for Vec<u32> {
    fn from(metrics: SourceMetrics<'_>) -> Self {
        let mut offsets = vec![0u32; metrics.0.len() + 1];
        let mut count = 0u32;
        for (byte_index, character) in metrics.0.char_indices() {
            offsets[byte_index] = count;
            let len = character.len_utf8();
            for slot in &mut offsets[byte_index + 1..byte_index + len] {
                *slot = count;
            }
            count += 1;
        }
        offsets[metrics.0.len()] = count;
        offsets
    }
}

struct SyntaxStack<'a> {
    stack: Vec<OpenSyntax>,
    roots: Vec<InlineSpanNode>,
    source: &'a str,
    char_offsets: &'a [u32],
    heading_level: Option<u8>,
    total_chars: u32,
}

impl From<SyntaxStack<'_>> for Vec<InlineSpanNode> {
    fn from(mut input: SyntaxStack<'_>) -> Self {
        let heading_prefix = input.heading_level.and_then(|level| {
            let level = level as usize;
            let bytes = input.source.as_bytes();
            if !(1..=6).contains(&level)
                || bytes.len() <= level
                || !bytes[..level].iter().all(|byte| *byte == b'#')
            {
                return None;
            }
            let first = input.source.get(level..)?.chars().next()?;
            first.is_whitespace().then_some(level + first.len_utf8())
        });
        while let Some(open) = input.stack.pop() {
            let node = InlineSpanNode::from((open, input.source, input.char_offsets));
            if let Some(top) = input.stack.last_mut() {
                top.children.push(node);
            } else {
                input.roots.push(node);
            }
        }
        if let Some(prefix_bytes) = heading_prefix {
            let prefix_chars = input.char_offsets[prefix_bytes];
            let children = Self::from(InlineLeaf {
                children: input.roots,
                start: prefix_chars,
                end: input.total_chars,
            });
            return vec![InlineSpanNode::Syntax {
                kind: InlineSpanKind::BlockMarker,
                start: 0,
                prefix_end: prefix_chars,
                suffix_start: input.total_chars,
                end: input.total_chars,
                children,
            }];
        }
        Self::from(InlineLeaf {
            children: input.roots,
            start: 0,
            end: input.total_chars,
        })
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

impl TryFrom<(&str, &Tag<'_>, usize, usize)> for OpenSyntax {
    type Error = ();

    fn try_from((source, tag, start, end): (&str, &Tag<'_>, usize, usize)) -> Result<Self, ()> {
        let slice = source.get(start..end).ok_or(())?;
        match tag {
            Tag::Strong => Ok(Self {
                kind: InlineSpanKind::Strong,
                start,
                end,
                prefix_end: Some((start + 2).min(end)),
                suffix_start: Some(end.saturating_sub(2).max(start)),
                children: Vec::new(),
            }),
            Tag::Emphasis => Ok(Self {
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
                Ok(Self {
                    kind: InlineSpanKind::Strike,
                    start,
                    end,
                    prefix_end: Some((start + delim).min(end)),
                    suffix_start: Some(end.saturating_sub(delim).max(start)),
                    children: Vec::new(),
                })
            }
            Tag::Link { link_type, .. } | Tag::Image { link_type, .. } => {
                Self::try_from(LinkSyntaxOpen {
                    source,
                    link_type: *link_type,
                    is_image: matches!(tag, Tag::Image { .. }),
                    start,
                    end,
                })
            }
            _ => Err(()),
        }
    }
}

impl From<(OpenSyntax, &str, &[u32])> for InlineSpanNode {
    fn from((open, source, char_offsets): (OpenSyntax, &str, &[u32])) -> Self {
        let prefix_end_byte = open
            .prefix_end
            .unwrap_or(open.start)
            .clamp(open.start, open.end);
        let suffix_start_byte = match open.suffix_start {
            Some(byte) => byte.clamp(prefix_end_byte, open.end),
            None => usize::from(LinkLabelScan {
                source,
                prefix_end: prefix_end_byte,
                end: open.end,
            })
            .clamp(prefix_end_byte, open.end),
        };
        let start = char_offsets[open.start];
        let prefix_end = char_offsets[prefix_end_byte];
        let suffix_start = char_offsets[suffix_start_byte];
        let end = char_offsets[open.end];
        let children = Vec::from(InlineLeaf {
            children: open.children,
            start: prefix_end,
            end: suffix_start,
        });
        Self::Syntax {
            kind: open.kind,
            start,
            prefix_end,
            suffix_start,
            end,
            children,
        }
    }
}

struct LinkSyntaxOpen<'a> {
    source: &'a str,
    link_type: LinkType,
    is_image: bool,
    start: usize,
    end: usize,
}

impl TryFrom<LinkSyntaxOpen<'_>> for OpenSyntax {
    type Error = ();

    fn try_from(open: LinkSyntaxOpen<'_>) -> Result<Self, ()> {
        match open.link_type {
            LinkType::WikiLink { has_pothole } => {
                let open_len = if open.is_image { 3 } else { 2 };
                let suffix_start = open.end.saturating_sub(2).max(open.start + open_len);
                let prefix_end = if has_pothole {
                    open.source
                        .get(open.start + open_len..suffix_start)
                        .and_then(|s| s.find('|'))
                        .map(|pipe| open.start + open_len + pipe + 1)
                        .unwrap_or(open.start + open_len)
                } else {
                    open.start + open_len
                };
                Ok(Self {
                    kind: InlineSpanKind::WikiLink,
                    start: open.start,
                    end: open.end,
                    prefix_end: Some(prefix_end),
                    suffix_start: Some(suffix_start),
                    children: Vec::new(),
                })
            }
            LinkType::Inline | LinkType::Reference | LinkType::Collapsed | LinkType::Shortcut => {
                let open_len = if open.is_image { 2 } else { 1 };
                let prefix_end = (open.start + open_len).min(open.end);
                Ok(Self {
                    kind: InlineSpanKind::Link,
                    start: open.start,
                    end: open.end,
                    prefix_end: Some(prefix_end),
                    suffix_start: None,
                    children: Vec::new(),
                })
            }
            _ => Err(()),
        }
    }
}

struct LinkLabelScan<'a> {
    source: &'a str,
    prefix_end: usize,
    end: usize,
}

impl From<LinkLabelScan<'_>> for usize {
    fn from(scan: LinkLabelScan<'_>) -> Self {
        let bytes = scan.source.as_bytes();
        let mut index = scan.prefix_end;
        let mut depth = 0usize;
        while index < scan.end {
            match bytes[index] {
                b'\\' if index + 1 < scan.end => {
                    let next_len = scan
                        .source
                        .get(index + 1..scan.end)
                        .and_then(|s| s.chars().next())
                        .map_or(1, char::len_utf8);
                    index += 1 + next_len;
                    continue;
                }
                b'`' => {
                    let run = bytes[index..scan.end]
                        .iter()
                        .take_while(|&&b| b == b'`')
                        .count();
                    let mut scan_idx = index + run;
                    let mut closed = None;
                    while scan_idx < scan.end {
                        if bytes[scan_idx] == b'`' {
                            let close = bytes[scan_idx..scan.end]
                                .iter()
                                .take_while(|&&b| b == b'`')
                                .count();
                            if close == run {
                                closed = Some(scan_idx + close);
                                break;
                            }
                            scan_idx += close;
                            continue;
                        }
                        scan_idx += 1;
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
        scan.end
    }
}

impl From<(&str, usize, usize, &[u32])> for InlineSpanNode {
    fn from((source, start, end, char_offsets): (&str, usize, usize, &[u32])) -> Self {
        let slice = source.get(start..end).unwrap_or_default();
        let run = slice.bytes().take_while(|byte| *byte == b'`').count();
        let prefix_byte = (start + run).min(end);
        let suffix_byte = end.saturating_sub(run).max(prefix_byte);
        let start_c = char_offsets[start];
        let prefix_c = char_offsets[prefix_byte];
        let suffix_c = char_offsets[suffix_byte];
        let end_c = char_offsets[end];
        Self::Syntax {
            kind: InlineSpanKind::Code,
            start: start_c,
            prefix_end: prefix_c,
            suffix_start: suffix_c,
            end: end_c,
            children: vec![Self::Text {
                start: prefix_c,
                end: suffix_c,
            }],
        }
    }
}

impl TryFrom<(&str, &str, usize, usize, &[u32])> for InlineSpanNode {
    type Error = ();

    fn try_from(
        (source, text, start, end, char_offsets): (&str, &str, usize, usize, &[u32]),
    ) -> Result<Self, ()> {
        let bytes = source.as_bytes();
        if text.is_empty() || start >= end || start == 0 {
            return Err(());
        }
        let escaped = *bytes.get(start).ok_or(())?;
        if !escaped.is_ascii_punctuation() || bytes[start - 1] != b'\\' {
            return Err(());
        }
        let mut slashes = 0usize;
        let mut cursor = start;
        while cursor > 0 && bytes[cursor - 1] == b'\\' {
            slashes += 1;
            cursor -= 1;
        }
        if slashes.is_multiple_of(2) {
            return Err(());
        }
        let start_c = char_offsets[start - 1];
        let prefix_c = char_offsets[start];
        let end_c = char_offsets[start + 1];
        Ok(Self::Syntax {
            kind: InlineSpanKind::Escape,
            start: start_c,
            prefix_end: prefix_c,
            suffix_start: end_c,
            end: end_c,
            children: vec![Self::Text {
                start: prefix_c,
                end: end_c,
            }],
        })
    }
}

struct InlineLeaf {
    children: Vec<InlineSpanNode>,
    start: u32,
    end: u32,
}

impl From<InlineLeaf> for Vec<InlineSpanNode> {
    fn from(leaf: InlineLeaf) -> Self {
        let mut nodes = Self::new();
        let mut cursor = leaf.start;
        for child in leaf.children {
            let (child_start, child_end) = match &child {
                InlineSpanNode::Text { start, end } | InlineSpanNode::Syntax { start, end, .. } => {
                    (*start, *end)
                }
            };
            if child_start < cursor || child_end > leaf.end {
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
        if cursor < leaf.end {
            nodes.push(InlineSpanNode::Text {
                start: cursor,
                end: leaf.end,
            });
        }
        nodes
    }
}
