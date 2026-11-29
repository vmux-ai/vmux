use pulldown_cmark::{Event, LinkType, Parser, Tag, TagEnd};

use crate::MarkdownParser;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InlineSpanKind {
    BlockMarker,
    Code,
    Strong,
    Emph,
    Strike,
    Link,
    WikiLink,
    Escape,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InlineSpanNode {
    Text {
        start: u32,
        end: u32,
    },
    Syntax {
        kind: InlineSpanKind,
        start: u32,
        prefix_end: u32,
        suffix_start: u32,
        end: u32,
        children: Vec<InlineSpanNode>,
    },
}

impl InlineSpanNode {
    pub fn start(&self) -> u32 {
        match self {
            Self::Text { start, .. } | Self::Syntax { start, .. } => *start,
        }
    }

    pub fn end(&self) -> u32 {
        match self {
            Self::Text { end, .. } | Self::Syntax { end, .. } => *end,
        }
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

#[derive(Clone, Copy)]
pub struct InlineSource<'a> {
    source: &'a str,
}

impl<'a> InlineSource<'a> {
    pub fn new(source: &'a str) -> Self {
        Self { source }
    }

    pub fn parse_nodes(self, heading_level: Option<u8>) -> Vec<InlineSpanNode> {
        let char_offsets = Self::byte_to_char_offsets(self.source);
        let total_chars = char_offsets[self.source.len()];
        let heading_prefix = Self::heading_prefix_bytes(self.source, heading_level);
        let mut stack: Vec<OpenSyntax> = Vec::new();
        let mut roots: Vec<InlineSpanNode> = Vec::new();
        let mut in_image = false;

        for (event, range) in
            Parser::new_ext(self.source, MarkdownParser::document_options()).into_offset_iter()
        {
            match event {
                Event::Start(tag) => {
                    if matches!(
                        tag,
                        Tag::Image {
                            link_type: LinkType::Inline
                                | LinkType::Reference
                                | LinkType::Collapsed
                                | LinkType::Shortcut,
                            ..
                        }
                    ) {
                        in_image = true;
                    }
                    if let Some(open) = self.open_syntax(&tag, range.start, range.end) {
                        stack.push(open);
                    }
                }
                Event::End(tag) => {
                    if matches!(tag, TagEnd::Image) {
                        in_image = false;
                    }
                    if Self::closes_syntax(&tag)
                        && let Some(open) = stack.pop()
                    {
                        let node = self.close_syntax(open, &char_offsets);
                        Self::push_node(&mut stack, &mut roots, node);
                    }
                }
                Event::Code(_) if !in_image => {
                    let node = self.code_span_node(range.start, range.end, &char_offsets);
                    Self::push_node(&mut stack, &mut roots, node);
                }
                Event::Text(text) if !in_image => {
                    self.record_child_bounds(&mut stack, range.start, range.end);
                    if let Some(escape) =
                        self.escape_node(&text, range.start, range.end, &char_offsets)
                    {
                        Self::push_node(&mut stack, &mut roots, escape);
                    }
                }
                Event::SoftBreak | Event::HardBreak if !in_image => {
                    self.record_child_bounds(&mut stack, range.start, range.end);
                }
                _ => {}
            }
        }
        while let Some(open) = stack.pop() {
            let node = self.close_syntax(open, &char_offsets);
            Self::push_node(&mut stack, &mut roots, node);
        }
        if let Some(prefix_bytes) = heading_prefix {
            let prefix_chars = char_offsets[prefix_bytes];
            let children = Self::fill_gaps(roots, prefix_chars, total_chars);
            return vec![InlineSpanNode::Syntax {
                kind: InlineSpanKind::BlockMarker,
                start: 0,
                prefix_end: prefix_chars,
                suffix_start: total_chars,
                end: total_chars,
                children,
            }];
        }
        Self::fill_gaps(roots, 0, total_chars)
    }

    pub fn rendered_char_offset(self, target: u32) -> u32 {
        let mut offset = 0u32;
        let mut source_end = 0usize;
        let mut code_block = false;
        let mut plain_image = false;
        for (event, range) in
            Parser::new_ext(self.source, MarkdownParser::document_options()).into_offset_iter()
        {
            let (text, is_inline_code) = match event {
                Event::Start(Tag::CodeBlock(_)) => {
                    code_block = true;
                    continue;
                }
                Event::End(TagEnd::CodeBlock) => {
                    code_block = false;
                    continue;
                }
                Event::Start(Tag::Image { link_type, .. }) => {
                    plain_image = !matches!(link_type, LinkType::WikiLink { .. });
                    continue;
                }
                Event::End(TagEnd::Image) => {
                    plain_image = false;
                    continue;
                }
                Event::Code(text) => (text, true),
                Event::Text(text) | Event::Html(text) => (text, false),
                Event::SoftBreak => (" ".into(), false),
                _ => continue,
            };
            if plain_image {
                continue;
            }
            let mut cursor = range.start;
            for character in text.chars() {
                if code_block && matches!(character, '\n' | '\r') {
                    continue;
                }
                let matched = Self::find_rendered_char(
                    self.source,
                    cursor,
                    range.end,
                    character,
                    is_inline_code,
                );
                let position = matched.map_or(cursor, |(pos, _)| pos);
                if offset == target {
                    return self.source[..position].chars().count() as u32;
                }
                offset = offset.saturating_add(1);
                if let Some((_, next)) = matched {
                    cursor = next.min(range.end);
                }
                source_end = cursor;
            }
        }
        self.source[..source_end].chars().count() as u32
    }

    fn find_rendered_char(
        source: &str,
        cursor: usize,
        end: usize,
        character: char,
        is_inline_code: bool,
    ) -> Option<(usize, usize)> {
        if cursor >= end || end > source.len() {
            return None;
        }
        let slice = &source[cursor..end];
        if is_inline_code && character == ' ' {
            for (rel, ch) in slice.char_indices() {
                if ch == ' ' || ch == '\n' {
                    let pos = cursor + rel;
                    return Some((pos, pos + ch.len_utf8()));
                }
                if ch == '\r' {
                    let pos = cursor + rel;
                    let step = if slice[rel..].starts_with("\r\n") {
                        2
                    } else {
                        1
                    };
                    return Some((pos, pos + step));
                }
            }
            return None;
        }
        let rel = slice.find(character)?;
        let pos = cursor + rel;
        Some((pos, pos + character.len_utf8()))
    }

    pub fn list_marker_prefix_len(line: &str) -> Option<(usize, usize)> {
        let mut is_list = false;
        let mut has_task = false;
        for (event, _) in
            Parser::new_ext(line, MarkdownParser::document_options()).into_offset_iter()
        {
            match event {
                Event::Start(Tag::Item) => {
                    is_list = true;
                }
                Event::TaskListMarker(_) => {
                    has_task = true;
                }
                _ => {}
            }
        }
        if !is_list {
            return None;
        }
        let chars: Vec<char> = line.chars().collect();
        let indent = chars
            .iter()
            .take_while(|character| character.is_whitespace())
            .count();
        let rest = &chars[indent..];
        let marker_end =
            if rest.len() >= 2 && matches!(rest[0], '-' | '*' | '+') && rest[1].is_whitespace() {
                2
            } else {
                let digits = rest
                    .iter()
                    .take_while(|character| character.is_ascii_digit())
                    .count();
                if digits == 0
                    || rest.len() <= digits + 1
                    || !matches!(rest[digits], '.' | ')')
                    || !rest[digits + 1].is_whitespace()
                {
                    return None;
                }
                digits + 2
            };
        let task = &rest[marker_end..];
        let task_prefix = if has_task
            && task.len() >= 4
            && task[0] == '['
            && matches!(task[1], ' ' | 'x' | 'X')
            && task[2] == ']'
            && task[3].is_whitespace()
        {
            4
        } else {
            0
        };
        Some((indent, indent + marker_end + task_prefix))
    }

    fn open_syntax(&self, tag: &Tag<'_>, start: usize, end: usize) -> Option<OpenSyntax> {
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
                            self.source[start + open_len..suffix_start]
                                .rfind('|')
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

    fn closes_syntax(tag: &TagEnd) -> bool {
        matches!(
            tag,
            TagEnd::Strong
                | TagEnd::Emphasis
                | TagEnd::Strikethrough
                | TagEnd::Link
                | TagEnd::Image
        )
    }

    fn close_syntax(&self, open: OpenSyntax, char_offsets: &[u32]) -> InlineSpanNode {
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
        let tail = &self.source[prefix_end..end];
        if let Some(close) = tail.rfind("](") {
            return prefix_end + close;
        }
        if let Some(close) = tail.rfind(']') {
            return prefix_end + close;
        }
        end
    }

    fn code_span_node(&self, start: usize, end: usize, char_offsets: &[u32]) -> InlineSpanNode {
        let slice = &self.source[start..end];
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

    fn escape_node(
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

    fn record_child_bounds(&self, stack: &mut [OpenSyntax], _start: usize, end: usize) {
        if let Some(top) = stack.last_mut()
            && top.kind == InlineSpanKind::Link
            && end <= top.end
        {
            top.suffix_start = Some(top.suffix_start.map_or(end, |prev| prev.max(end)));
        }
    }

    fn push_node(stack: &mut [OpenSyntax], roots: &mut Vec<InlineSpanNode>, node: InlineSpanNode) {
        if let Some(top) = stack.last_mut() {
            top.children.push(node);
        } else {
            roots.push(node);
        }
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

    fn heading_prefix_bytes(source: &str, heading_level: Option<u8>) -> Option<usize> {
        let level = heading_level? as usize;
        if !(1..=6).contains(&level) {
            return None;
        }
        let bytes = source.as_bytes();
        if bytes.len() <= level || !bytes[..level].iter().all(|byte| *byte == b'#') {
            return None;
        }
        let rest = &source[level..];
        let first = rest.chars().next()?;
        if !first.is_whitespace() {
            return None;
        }
        Some(level + first.len_utf8())
    }

    fn byte_to_char_offsets(source: &str) -> Vec<u32> {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn live_preview(source: &str, heading_level: Option<u8>, caret: u32) -> String {
        let chars: Vec<char> = source.chars().collect();
        let nodes = InlineSource::new(source).parse_nodes(heading_level);
        let mut output = String::new();
        append_live(&chars, &nodes, caret, &mut output);
        output
    }

    fn append_live(source: &[char], nodes: &[InlineSpanNode], caret: u32, output: &mut String) {
        for node in nodes {
            match node {
                InlineSpanNode::Text { start, end } => {
                    for character in &source[*start as usize..*end as usize] {
                        output.push(if *character == '\n' { ' ' } else { *character });
                    }
                }
                InlineSpanNode::Syntax {
                    start,
                    prefix_end,
                    suffix_start,
                    end,
                    children,
                    ..
                } => {
                    let reveal = *start <= caret && caret <= *end;
                    if reveal {
                        output.extend(&source[*start as usize..*prefix_end as usize]);
                    }
                    append_live(source, children, caret, output);
                    if reveal {
                        output.extend(&source[*suffix_start as usize..*end as usize]);
                    }
                }
            }
        }
    }

    #[test]
    fn reveals_only_active_inline_syntax_and_unicode_positions() {
        let source = "日本 `code` and **bold** with [link](https://vmux.ai)";
        assert_eq!(
            live_preview(source, None, 1),
            "日本 code and bold with link"
        );
        assert_eq!(
            live_preview(source, None, 5),
            "日本 `code` and bold with link"
        );
        assert_eq!(
            live_preview(source, None, 17),
            "日本 code and **bold** with link"
        );
        assert_eq!(
            live_preview(source, None, 32),
            "日本 code and bold with [link](https://vmux.ai)"
        );
    }

    #[test]
    fn uses_wiki_link_label_and_ignores_wiki_links_inside_code() {
        let source = "See [[projects/vmux|vmux project]] and `[[literal]]` now";
        assert_eq!(
            live_preview(source, None, 1),
            "See vmux project and [[literal]] now"
        );
        assert_eq!(
            live_preview(source, None, 10),
            "See [[projects/vmux|vmux project]] and [[literal]] now"
        );
    }

    #[test]
    fn heading_marker_and_escapes_preserve_unicode_offsets() {
        let source = "## 日本語 **太字** \\*文字\\*";
        assert_eq!(live_preview(source, Some(2), 1), "## 日本語 太字 *文字*");
        assert_eq!(
            live_preview(source, Some(2), 9),
            "## 日本語 **太字** *文字*"
        );
        assert_eq!(live_preview(source, Some(2), 5), "## 日本語 太字 *文字*");
    }

    #[test]
    fn rendered_char_offset_stays_on_utf8_boundaries_for_multiline_code_spans_with_emoji() {
        let source = "`a\né 😀`";
        for target in 0..8 {
            let mapped = InlineSource::new(source).rendered_char_offset(target);
            assert!(mapped as usize <= source.chars().count());
        }
        assert_eq!(InlineSource::new(source).rendered_char_offset(2), 3);
        assert_eq!(InlineSource::new(source).rendered_char_offset(4), 5);
    }

    #[test]
    fn list_prefix_uses_markdown_parser() {
        assert_eq!(InlineSource::list_marker_prefix_len("- item"), Some((0, 2)));
        assert_eq!(
            InlineSource::list_marker_prefix_len("  12. item"),
            Some((2, 6))
        );
        assert_eq!(
            InlineSource::list_marker_prefix_len("- [ ] task"),
            Some((0, 6))
        );
        assert_eq!(
            InlineSource::list_marker_prefix_len("  * [x] done"),
            Some((2, 8))
        );
        assert_eq!(InlineSource::list_marker_prefix_len("paragraph"), None);
    }
}
