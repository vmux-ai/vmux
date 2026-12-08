use std::collections::BTreeMap;

use super::{MdxBlock, MdxDocument, MdxTag};

pub fn parse_document(raw: &str) -> Result<MdxDocument, String> {
    let normalized = raw.replace("\r\n", "\n");
    let (frontmatter, lists, body) = split_frontmatter(&normalized)?;
    let blocks = parse_blocks(body)?;
    Ok(MdxDocument {
        frontmatter,
        lists,
        blocks,
    })
}

type FrontmatterSplit<'a> = (
    BTreeMap<String, String>,
    BTreeMap<String, Vec<String>>,
    &'a str,
);

fn split_frontmatter(input: &str) -> Result<FrontmatterSplit<'_>, String> {
    let mut frontmatter = BTreeMap::new();
    let mut lists: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let Some(rest) = input.strip_prefix("---\n") else {
        return Ok((frontmatter, lists, input));
    };
    let Some((header, body)) = rest.split_once("\n---\n") else {
        return Err("unclosed frontmatter block (expected closing '---')".to_string());
    };
    let mut current_list: Option<String> = None;
    for raw_line in header.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some(item) = trimmed.strip_prefix("- ") {
            let Some(key) = current_list.as_ref() else {
                return Err(format!(
                    "frontmatter list item without parent key: {raw_line}"
                ));
            };
            lists
                .entry(key.clone())
                .or_default()
                .push(unquote(item.trim()));
            continue;
        }
        let Some((key, value)) = raw_line.split_once(':') else {
            return Err(format!("invalid frontmatter line: {raw_line}"));
        };
        let key = key.trim().to_string();
        let value = value.trim();
        if value.is_empty() {
            current_list = Some(key);
        } else if value.starts_with('[') && value.ends_with(']') {
            current_list = None;
            let inner = &value[1..value.len() - 1];
            let items = inner
                .split(',')
                .map(str::trim)
                .filter(|item| !item.is_empty())
                .map(unquote)
                .collect();
            lists.insert(key, items);
        } else {
            current_list = None;
            frontmatter.insert(key, unquote(value));
        }
    }
    Ok((frontmatter, lists, body))
}

fn unquote(value: &str) -> String {
    if value.len() >= 2
        && ((value.starts_with('"') && value.ends_with('"'))
            || (value.starts_with('\'') && value.ends_with('\'')))
    {
        value[1..value.len() - 1]
            .replace("\\\"", "\"")
            .replace("\\n", "\n")
    } else {
        value.to_string()
    }
}

pub fn parse_blocks(body: &str) -> Result<Vec<MdxBlock>, String> {
    let lines: Vec<&str> = body.lines().collect();
    let mut blocks = Vec::new();
    let mut i = 0usize;
    while i < lines.len() {
        let trimmed = lines[i].trim();
        if trimmed.is_empty() {
            i += 1;
            continue;
        }
        if let Some(info) = trimmed.strip_prefix("```") {
            let (block, next) = parse_code_fence(info.trim(), &lines, i + 1)?;
            blocks.push(block);
            i = next;
            continue;
        }
        if trimmed.starts_with('<')
            && trimmed
                .as_bytes()
                .get(1)
                .is_some_and(u8::is_ascii_uppercase)
        {
            let (tag, next) = parse_tag(&lines, i)?;
            blocks.push(MdxBlock::Tag(tag));
            i = next;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("### ") {
            blocks.push(MdxBlock::Heading {
                level: 3,
                text: rest.trim().to_string(),
            });
            i += 1;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("## ") {
            blocks.push(MdxBlock::Heading {
                level: 2,
                text: rest.trim().to_string(),
            });
            i += 1;
            continue;
        }
        if trimmed.starts_with('|')
            && i + 1 < lines.len()
            && is_table_separator(lines[i + 1].trim())
        {
            let (table, next) = parse_table(&lines, i);
            blocks.push(table);
            i = next;
            continue;
        }
        if trimmed.starts_with("- ") {
            let mut items = Vec::new();
            while i < lines.len() {
                if let Some(item) = lines[i].trim().strip_prefix("- ") {
                    items.push(item.trim().to_string());
                    i += 1;
                } else {
                    break;
                }
            }
            blocks.push(MdxBlock::BulletList(items));
            continue;
        }
        let mut para = Vec::new();
        while i < lines.len() {
            let cur = lines[i].trim();
            if cur.is_empty()
                || cur.starts_with("```")
                || cur.starts_with("## ")
                || cur.starts_with("### ")
                || cur.starts_with("- ")
                || (cur.starts_with('<')
                    && cur.as_bytes().get(1).is_some_and(u8::is_ascii_uppercase))
            {
                break;
            }
            para.push(cur);
            i += 1;
        }
        if !para.is_empty() {
            blocks.push(MdxBlock::Paragraph(para.join(" ")));
        }
    }
    Ok(blocks)
}

fn parse_code_fence(info: &str, lines: &[&str], mut i: usize) -> Result<(MdxBlock, usize), String> {
    let mut lang = String::new();
    let mut attrs = BTreeMap::new();
    if let Some((first, rest)) = info.split_once(char::is_whitespace) {
        lang = first.trim().to_string();
        attrs = parse_attrs(rest.trim())?;
    } else if !info.is_empty() {
        lang = info.to_string();
    }
    let mut code_lines = Vec::new();
    let mut closed = false;
    while i < lines.len() {
        if lines[i].trim() == "```" {
            i += 1;
            closed = true;
            break;
        }
        code_lines.push(lines[i]);
        i += 1;
    }
    if !closed {
        return Err(format!("unclosed code fence for lang '{lang}'"));
    }
    let label = attrs.remove("label").unwrap_or_else(|| {
        if lang.is_empty() {
            "Code".into()
        } else {
            lang.clone()
        }
    });
    let toast_key = attrs
        .remove("toast")
        .unwrap_or_else(|| "toast-code-copied".to_string());
    let try_prompt = attrs.remove("try_prompt");
    let try_url = attrs.remove("try_url");
    Ok((
        MdxBlock::CodeFence {
            lang,
            label,
            code: code_lines.join("\n"),
            toast_key,
            try_prompt,
            try_url,
        },
        i,
    ))
}

fn parse_tag(lines: &[&str], start: usize) -> Result<(MdxTag, usize), String> {
    let mut open_buf = String::new();
    let mut i = start;
    let open_end = loop {
        if i >= lines.len() {
            return Err(format!(
                "unclosed MDX opening tag starting at line {}",
                start + 1
            ));
        }
        if !open_buf.is_empty() {
            open_buf.push(' ');
        }
        open_buf.push_str(lines[i].trim());
        i += 1;
        if let Some(pos) = find_tag_close(&open_buf) {
            break pos;
        }
    };
    let inside = &open_buf[1..open_end];
    let self_closing = inside.trim_end().ends_with('/');
    let inside = if self_closing {
        inside.trim_end().trim_end_matches('/').trim()
    } else {
        inside.trim()
    };
    let (name, attr_str) = match inside.split_once(char::is_whitespace) {
        Some((name, rest)) => (name.to_string(), rest.trim()),
        None => (inside.to_string(), ""),
    };
    let attrs = parse_attrs(attr_str)?;
    let trailing = open_buf[open_end + 1..].trim();
    if self_closing {
        return Ok((
            MdxTag {
                name,
                attrs,
                body: String::new(),
            },
            i,
        ));
    }
    let close_token = format!("</{name}>");
    if let Some(inline_body) = trailing.strip_suffix(&close_token) {
        return Ok((
            MdxTag {
                name,
                attrs,
                body: inline_body.trim().to_string(),
            },
            i,
        ));
    }
    let mut body_lines = Vec::new();
    if !trailing.is_empty() {
        body_lines.push(trailing);
    }
    let mut depth = 1usize;
    let open_prefix = format!("<{name}");
    while i < lines.len() {
        let trimmed = lines[i].trim();
        if trimmed == close_token {
            depth -= 1;
            i += 1;
            if depth == 0 {
                return Ok((
                    MdxTag {
                        name,
                        attrs,
                        body: body_lines.join("\n").trim().to_string(),
                    },
                    i,
                ));
            }
            body_lines.push(lines[i - 1]);
            continue;
        }
        if trimmed.starts_with(&open_prefix)
            && !trimmed.ends_with("/>")
            && !trimmed.contains(&close_token)
            && trimmed
                .as_bytes()
                .get(open_prefix.len())
                .is_none_or(|b| b.is_ascii_whitespace() || *b == b'>')
        {
            depth += 1;
        }
        body_lines.push(lines[i]);
        i += 1;
    }
    Err(format!("unclosed MDX tag <{name}>"))
}

fn find_tag_close(s: &str) -> Option<usize> {
    let mut in_quote = None;
    let mut escaped = false;
    for (idx, ch) in s.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' && in_quote.is_some() {
            escaped = true;
            continue;
        }
        match in_quote {
            Some(q) if ch == q => in_quote = None,
            Some(_) => {}
            None if ch == '"' || ch == '\'' => in_quote = Some(ch),
            None if ch == '>' => return Some(idx),
            None => {}
        }
    }
    None
}

pub fn parse_attrs(input: &str) -> Result<BTreeMap<String, String>, String> {
    let mut attrs = BTreeMap::new();
    let bytes = input.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let key_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'/'
        {
            i += 1;
        }
        let key = input[key_start..i].to_string();
        if key.is_empty() {
            return Err(format!("unexpected character in MDX attributes: {input}"));
        }
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i >= bytes.len() {
                return Err(format!("missing attribute value for '{key}'"));
            }
            let quote = bytes[i];
            if quote == b'"' || quote == b'\'' {
                i += 1;
                let mut val = String::new();
                let mut closed = false;
                while i < bytes.len() {
                    if bytes[i] == b'\\' && i + 1 < bytes.len() {
                        i += 1;
                        let ch = input[i..].chars().next().unwrap();
                        val.push(ch);
                        i += ch.len_utf8();
                        continue;
                    }
                    if bytes[i] == quote {
                        i += 1;
                        closed = true;
                        break;
                    }
                    let ch = input[i..].chars().next().unwrap();
                    val.push(ch);
                    i += ch.len_utf8();
                }
                if !closed {
                    return Err(format!("unclosed quoted attribute '{key}'"));
                }
                attrs.insert(key, val);
            } else {
                let val_start = i;
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                attrs.insert(key, input[val_start..i].to_string());
            }
        } else {
            attrs.insert(key, "true".to_string());
        }
    }
    Ok(attrs)
}

fn is_table_separator(line: &str) -> bool {
    line.starts_with('|')
        && line.contains('-')
        && line
            .chars()
            .all(|ch| matches!(ch, '|' | '-' | ':' | ' ' | '\t'))
}

fn split_table_row(line: &str) -> Vec<String> {
    let trimmed = line.trim().trim_start_matches('|').trim_end_matches('|');
    trimmed
        .split('|')
        .map(|cell| cell.trim().to_string())
        .collect()
}

fn parse_table(lines: &[&str], start: usize) -> (MdxBlock, usize) {
    let headers = split_table_row(lines[start]);
    let mut rows = Vec::new();
    let mut i = start + 2;
    while i < lines.len() {
        let trimmed = lines[i].trim();
        if !trimmed.starts_with('|') {
            break;
        }
        rows.push(split_table_row(trimmed));
        i += 1;
    }
    (MdxBlock::Table { headers, rows }, i)
}
