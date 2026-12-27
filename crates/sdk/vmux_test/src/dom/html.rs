use super::{DomNode, DomSnapshot};

const VOID_TAGS: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

impl From<String> for DomSnapshot {
    fn from(html: String) -> Self {
        Self::from(html.as_str())
    }
}

impl From<&str> for DomSnapshot {
    fn from(html: &str) -> Self {
        let mut nodes: Vec<DomNode> = Vec::new();
        let mut stack: Vec<usize> = Vec::new();
        let mut rest = html;

        while !rest.is_empty() {
            if let Some(after_comment) = rest.strip_prefix("<!--") {
                match after_comment.split_once("-->") {
                    Some((_, tail)) => rest = tail,
                    None => break,
                }
                continue;
            }
            if let Some(after_decl) = rest.strip_prefix("<!").or_else(|| rest.strip_prefix("<?")) {
                match after_decl.split_once('>') {
                    Some((_, tail)) => rest = tail,
                    None => break,
                }
                continue;
            }
            if let Some(after_close) = rest.strip_prefix("</") {
                let (raw_tag, tail) = after_close.split_once('>').unwrap_or((after_close, ""));
                let closing_tag = raw_tag.trim().to_ascii_lowercase();
                rest = tail;
                if let Some(match_idx) = stack
                    .iter()
                    .rposition(|&node_idx| nodes[node_idx].tag == closing_tag)
                {
                    while stack.len() > match_idx {
                        if let Some(finished_idx) = stack.pop() {
                            let raw_text = nodes[finished_idx].text.clone();
                            if let Some(&parent_idx) = stack.last() {
                                nodes[parent_idx].text.push_str(&raw_text);
                            }
                            let _ = TextNormalize::from(&mut nodes[finished_idx].text);
                        }
                    }
                }
                continue;
            }
            if rest.starts_with('<') {
                if let Ok(slice) = TagSlice::try_from(rest) {
                    rest = slice.tail;
                    let mut node = DomNode::from(slice);
                    let parent = stack.last().copied();
                    node.parent = parent;
                    let node_idx = nodes.len();
                    nodes.push(node);
                    if let Some(parent_idx) = parent {
                        nodes[parent_idx].children.push(node_idx);
                    }
                    if !slice.self_closing {
                        stack.push(node_idx);
                    }
                    continue;
                }
                rest = rest.get(1..).unwrap_or("");
                continue;
            }
            let (text_chunk, tail) = match rest.find('<') {
                Some(offset) => (
                    rest.get(..offset).unwrap_or(""),
                    rest.get(offset..).unwrap_or(""),
                ),
                None => (rest, ""),
            };
            if let Some(&current_idx) = stack.last() {
                let _ = EntityAppend::from((text_chunk, &mut nodes[current_idx].text));
            }
            rest = tail;
        }

        while let Some(finished_idx) = stack.pop() {
            let raw_text = nodes[finished_idx].text.clone();
            if let Some(&parent_idx) = stack.last() {
                nodes[parent_idx].text.push_str(&raw_text);
            }
            let _ = TextNormalize::from(&mut nodes[finished_idx].text);
        }

        Self {
            html: html.to_string(),
            nodes,
            parsed_html: html.to_string(),
        }
    }
}

#[derive(Clone, Copy)]
struct TagSlice<'a> {
    tag: &'a str,
    attrs: &'a str,
    self_closing: bool,
    tail: &'a str,
}

impl<'a> TryFrom<&'a str> for TagSlice<'a> {
    type Error = ();

    fn try_from(input: &'a str) -> Result<Self, Self::Error> {
        let after_lt = input.strip_prefix('<').ok_or(())?;
        let mut quote: Option<char> = None;
        let mut close_offset: Option<usize> = None;
        for (idx, ch) in after_lt.char_indices() {
            if let Some(active) = quote {
                if ch == active {
                    quote = None;
                }
            } else if ch == '"' || ch == '\'' {
                quote = Some(ch);
            } else if ch == '>' {
                close_offset = Some(idx);
                break;
            }
        }
        let end = close_offset.ok_or(())?;
        let inner = after_lt.get(..end).ok_or(())?.trim();
        let tail = after_lt.get(end + 1..).unwrap_or("");
        let (content, trailing_slash) = match inner.strip_suffix('/') {
            Some(trimmed) => (trimmed.trim_end(), true),
            None => (inner, false),
        };
        if content.is_empty() {
            return Err(());
        }
        let (tag, attrs) = match content.find(|ch: char| ch.is_ascii_whitespace()) {
            Some(offset) => (
                content.get(..offset).ok_or(())?,
                content.get(offset..).unwrap_or("").trim(),
            ),
            None => (content, ""),
        };
        if !tag.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_' || byte == b':'
        }) {
            return Err(());
        }
        let self_closing =
            trailing_slash || VOID_TAGS.iter().any(|void| void.eq_ignore_ascii_case(tag));
        Ok(Self {
            tag,
            attrs,
            self_closing,
            tail,
        })
    }
}

impl From<TagSlice<'_>> for DomNode {
    fn from(slice: TagSlice<'_>) -> Self {
        let mut node = Self {
            tag: slice.tag.to_ascii_lowercase(),
            ..Self::default()
        };
        let mut rest = slice.attrs.trim_start();
        while !rest.is_empty() {
            let name_end = rest
                .find(|ch: char| ch.is_ascii_whitespace() || ch == '=' || ch == '/')
                .unwrap_or(rest.len());
            let raw_name = rest.get(..name_end).unwrap_or("");
            if raw_name.is_empty() {
                rest = rest
                    .chars()
                    .next()
                    .and_then(|ch| rest.get(ch.len_utf8()..))
                    .unwrap_or("")
                    .trim_start();
                continue;
            }
            let name = raw_name.to_ascii_lowercase();
            rest = rest.get(name_end..).unwrap_or("").trim_start();
            let mut value = String::new();
            if let Some(after_eq) = rest.strip_prefix('=') {
                let val_part = after_eq.trim_start();
                if let Some(quoted) = val_part.strip_prefix('"') {
                    let (raw_val, tail) = quoted.split_once('"').unwrap_or((quoted, ""));
                    let _ = EntityAppend::from((raw_val, &mut value));
                    rest = tail.trim_start();
                } else if let Some(quoted) = val_part.strip_prefix('\'') {
                    let (raw_val, tail) = quoted.split_once('\'').unwrap_or((quoted, ""));
                    let _ = EntityAppend::from((raw_val, &mut value));
                    rest = tail.trim_start();
                } else {
                    let val_end = val_part
                        .find(|ch: char| ch.is_ascii_whitespace())
                        .unwrap_or(val_part.len());
                    let raw_val = val_part.get(..val_end).unwrap_or("");
                    let _ = EntityAppend::from((raw_val, &mut value));
                    rest = val_part.get(val_end..).unwrap_or("").trim_start();
                }
            }
            if name == "id" {
                node.id = Some(value.clone());
            } else if name == "class" {
                node.classes
                    .extend(value.split_ascii_whitespace().map(str::to_string));
            }
            node.attributes.push((name, value));
        }
        node
    }
}

#[derive(Clone, Copy)]
struct EntityAppend;

impl From<(&str, &mut String)> for EntityAppend {
    fn from((raw, out): (&str, &mut String)) -> Self {
        let mut rest = raw;
        while let Some((before, after)) = rest.split_once('&') {
            out.push_str(before);
            if let Some(tail) = after.strip_prefix("amp;") {
                out.push('&');
                rest = tail;
            } else if let Some(tail) = after.strip_prefix("lt;") {
                out.push('<');
                rest = tail;
            } else if let Some(tail) = after.strip_prefix("gt;") {
                out.push('>');
                rest = tail;
            } else if let Some(tail) = after.strip_prefix("quot;") {
                out.push('"');
                rest = tail;
            } else if let Some(tail) = after
                .strip_prefix("#39;")
                .or_else(|| after.strip_prefix("apos;"))
            {
                out.push('\'');
                rest = tail;
            } else {
                out.push('&');
                rest = after;
            }
        }
        out.push_str(rest);
        Self
    }
}

#[derive(Clone, Copy)]
struct TextNormalize;

impl From<&mut String> for TextNormalize {
    fn from(text: &mut String) -> Self {
        let mut normalized = String::with_capacity(text.len());
        let mut pending_space = false;
        for ch in text.chars() {
            if ch.is_whitespace() {
                if !normalized.is_empty() {
                    pending_space = true;
                }
            } else {
                if pending_space {
                    normalized.push(' ');
                    pending_space = false;
                }
                normalized.push(ch);
            }
        }
        *text = normalized;
        Self
    }
}
