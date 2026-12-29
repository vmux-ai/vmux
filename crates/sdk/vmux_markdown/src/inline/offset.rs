use pulldown_cmark::{Event, LinkType, Parser, Tag, TagEnd};

use crate::Parser as MarkdownParser;

pub(super) struct RenderedOffset<'a> {
    pub(super) source: &'a str,
    pub(super) target: u32,
}

impl From<RenderedOffset<'_>> for u32 {
    fn from(input: RenderedOffset<'_>) -> Self {
        let mut offset = 0u32;
        let mut source_end = 0usize;
        let mut code_block = false;
        let mut plain_images = Vec::new();
        let mut image_depth = 0usize;
        for (event, range) in
            Parser::new_ext(input.source, MarkdownParser::DOCUMENT_OPTIONS).into_offset_iter()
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
                    let is_plain = !matches!(link_type, LinkType::WikiLink { .. });
                    plain_images.push(is_plain);
                    if is_plain {
                        image_depth += 1;
                    }
                    continue;
                }
                Event::End(TagEnd::Image) => {
                    if plain_images.pop() == Some(true) {
                        image_depth = image_depth.saturating_sub(1);
                    }
                    continue;
                }
                Event::Code(text) => (text, true),
                Event::Text(text) | Event::Html(text) => (text, false),
                Event::SoftBreak => (" ".into(), false),
                _ => continue,
            };
            if image_depth > 0 {
                continue;
            }
            let mut cursor = range.start;
            for character in text.chars() {
                if code_block && matches!(character, '\n' | '\r') {
                    continue;
                }
                let matched = Option::from(CodeCharScan {
                    source: input.source,
                    cursor,
                    end: range.end,
                    character,
                    is_inline_code,
                });
                let position = matched.map_or(cursor, |(pos, _)| pos);
                if offset == input.target {
                    return input
                        .source
                        .get(..position)
                        .unwrap_or_default()
                        .chars()
                        .count() as u32;
                }
                offset = offset.saturating_add(1);
                if let Some((_, next)) = matched {
                    cursor = next.min(range.end);
                }
                source_end = cursor;
            }
        }
        input
            .source
            .get(..source_end)
            .unwrap_or_default()
            .chars()
            .count() as u32
    }
}

struct CodeCharScan<'a> {
    source: &'a str,
    cursor: usize,
    end: usize,
    character: char,
    is_inline_code: bool,
}

impl From<CodeCharScan<'_>> for Option<(usize, usize)> {
    fn from(scan: CodeCharScan<'_>) -> Self {
        if scan.cursor >= scan.end || scan.end > scan.source.len() {
            return None;
        }
        let slice = scan.source.get(scan.cursor..scan.end)?;
        if scan.is_inline_code && scan.character == ' ' {
            for (rel, ch) in slice.char_indices() {
                if ch == ' ' || ch == '\n' {
                    let pos = scan.cursor + rel;
                    return Some((pos, pos + ch.len_utf8()));
                }
                if ch == '\r' {
                    let pos = scan.cursor + rel;
                    let step = if slice.get(rel..).is_some_and(|s| s.starts_with("\r\n")) {
                        2
                    } else {
                        1
                    };
                    return Some((pos, pos + step));
                }
            }
            return None;
        }
        let rel = slice.find(scan.character)?;
        let pos = scan.cursor + rel;
        Some((pos, pos + scan.character.len_utf8()))
    }
}

pub(super) struct ListMarkerPrefix<'a>(pub(super) &'a str);

impl From<ListMarkerPrefix<'_>> for Option<(usize, usize)> {
    fn from(prefix: ListMarkerPrefix<'_>) -> Self {
        let mut is_list = false;
        let mut has_task = false;
        for (event, _) in
            Parser::new_ext(prefix.0, MarkdownParser::DOCUMENT_OPTIONS).into_offset_iter()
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
        let chars: Vec<char> = prefix.0.chars().collect();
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
}
