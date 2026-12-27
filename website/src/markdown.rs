use std::mem;

use dioxus::prelude::*;

use crate::i18n::{localize_href, t};
use crate::sdk::CodeBlock;

include!(concat!(env!("OUT_DIR"), "/generated_highlights.rs"));

const RUST_KEYWORDS: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern",
    "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub",
    "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type",
    "unsafe", "use", "where", "while",
];

fn snippet_key(lang: &str, code: &str) -> u128 {
    let token = lang.split([' ', '\t', ',']).next().unwrap_or(lang);
    let mut hash: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    for b in token.bytes() {
        hash ^= u128::from(b.to_ascii_lowercase());
        hash = hash.wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013b);
    }
    hash ^= 0xff;
    hash = hash.wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013b);
    for b in code.bytes() {
        hash ^= u128::from(b);
        hash = hash.wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013b);
    }
    hash
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn push_escaped(out: &mut String, s: &str) {
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
}

pub(crate) fn lookup_prehighlighted(lang: &str, code: &str) -> Option<&'static str> {
    let key = snippet_key(lang, code);
    PREHIGHLIGHTED
        .binary_search_by_key(&key, |&(k, _)| k)
        .ok()
        .map(|idx| PREHIGHLIGHTED[idx].1)
}

pub fn highlight_code(lang: &str, code: &str) -> String {
    if let Some(html) = lookup_prehighlighted(lang, code) {
        return html.to_owned();
    }
    fallback_highlight(lang, code)
}

fn fallback_highlight(lang: &str, code: &str) -> String {
    let token = lang
        .split([' ', '\t', ','])
        .next()
        .unwrap_or(lang)
        .to_ascii_lowercase();
    if matches!(token.as_str(), "bash" | "sh" | "zsh" | "shell") {
        return fallback_shell(code);
    }
    if matches!(token.as_str(), "rust" | "rs") {
        return fallback_rust(code);
    }
    escape_html(code)
}

fn fallback_shell(code: &str) -> String {
    let mut out = String::with_capacity(code.len());
    for line in code.split_inclusive('\n') {
        let trimmed = line.trim();
        if trimmed.starts_with('#') {
            out.push_str("<span class=\"syn-comment\">");
            push_escaped(&mut out, line);
            out.push_str("</span>");
            continue;
        }
        if !trimmed.is_empty() && !trimmed.starts_with('$') {
            out.push_str("<span class=\"select-none text-white/40\">$ </span>");
        }
        push_escaped(&mut out, line);
    }
    out
}

fn fallback_rust(code: &str) -> String {
    let bytes = code.as_bytes();
    let mut out = String::with_capacity(code.len() * 2);
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            let start = i;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    i += 2;
                    continue;
                }
                i += 1;
                if bytes[i - 1] == b'"' {
                    break;
                }
            }
            out.push_str("<span class=\"syn-string\">");
            push_escaped(&mut out, &code[start..i]);
            out.push_str("</span>");
            continue;
        }
        if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let word = &code[start..i];
            if RUST_KEYWORDS.contains(&word) {
                out.push_str("<span class=\"syn-keyword\">");
                out.push_str(word);
                out.push_str("</span>");
            } else if word.as_bytes()[0].is_ascii_uppercase() {
                out.push_str("<span class=\"syn-entity\">");
                out.push_str(word);
                out.push_str("</span>");
            } else {
                out.push_str(word);
            }
            continue;
        }
        let ch = code[i..].chars().next().unwrap();
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
        i += ch.len_utf8();
    }
    out
}

#[derive(Clone, PartialEq)]
enum MarkdownBlock {
    Heading {
        level: u8,
        text: String,
    },
    Paragraph(String),
    BulletList(Vec<String>),
    CodeFence {
        lang: String,
        code: String,
    },
    Table {
        headers: Vec<String>,
        rows: Vec<Vec<String>>,
    },
}

#[derive(Clone, PartialEq)]
enum InlineRun {
    Text(String),
    Code(String),
    Strong(String),
    Link {
        label: String,
        code_label: bool,
        href: String,
    },
}

fn parse_markdown_blocks(raw: &str, skip_title: bool) -> Vec<MarkdownBlock> {
    let normalized = raw.replace("\r\n", "\n");
    let lines: Vec<&str> = normalized.lines().collect();
    let mut blocks = Vec::new();
    let mut skipped_h1 = false;
    let mut i = 0usize;

    while i < lines.len() {
        let trimmed = lines[i].trim();
        if trimmed.is_empty() {
            i += 1;
            continue;
        }
        if let Some(info) = trimmed.strip_prefix("```") {
            let (block, next) = parse_md_fence(info, &lines, i + 1);
            blocks.push(block);
            i = next;
            continue;
        }
        if let Some((level, text)) = parse_md_heading(trimmed) {
            i += 1;
            if level == 1 && skip_title && !skipped_h1 {
                skipped_h1 = true;
                continue;
            }
            blocks.push(MarkdownBlock::Heading { level, text });
            continue;
        }
        if trimmed.starts_with('|') && i + 1 < lines.len() && is_md_table_sep(lines[i + 1].trim()) {
            let (block, next) = parse_md_table(&lines, i);
            blocks.push(block);
            i = next;
            continue;
        }
        if trimmed.starts_with("- ") || trimmed.starts_with("* ") {
            let (items, next) = parse_md_list(&lines, i);
            blocks.push(MarkdownBlock::BulletList(items));
            i = next;
            continue;
        }
        let (para, next) = parse_md_paragraph(&lines, i);
        if !para.is_empty() {
            blocks.push(MarkdownBlock::Paragraph(para));
        }
        i = next;
    }
    blocks
}

fn parse_md_fence(info: &str, lines: &[&str], mut i: usize) -> (MarkdownBlock, usize) {
    let lang = info.split_whitespace().next().unwrap_or("").to_string();
    let mut code_lines = Vec::new();
    while i < lines.len() && lines[i].trim() != "```" {
        code_lines.push(lines[i]);
        i += 1;
    }
    if i < lines.len() {
        i += 1;
    }
    (
        MarkdownBlock::CodeFence {
            lang,
            code: code_lines.join("\n"),
        },
        i,
    )
}

fn parse_md_heading(trimmed: &str) -> Option<(u8, String)> {
    if let Some(rest) = trimmed.strip_prefix("### ") {
        Some((3, rest.trim().to_string()))
    } else if let Some(rest) = trimmed.strip_prefix("## ") {
        Some((2, rest.trim().to_string()))
    } else {
        trimmed
            .strip_prefix("# ")
            .map(|rest| (1, rest.trim().to_string()))
    }
}

fn parse_md_table(lines: &[&str], start: usize) -> (MarkdownBlock, usize) {
    let headers = split_md_table_row(lines[start].trim());
    let mut rows = Vec::new();
    let mut i = start + 2;
    while i < lines.len() && lines[i].trim().starts_with('|') {
        rows.push(split_md_table_row(lines[i].trim()));
        i += 1;
    }
    (MarkdownBlock::Table { headers, rows }, i)
}

fn parse_md_list(lines: &[&str], mut i: usize) -> (Vec<String>, usize) {
    let mut items = Vec::new();
    while i < lines.len() {
        let cur = lines[i].trim();
        if let Some(item) = cur.strip_prefix("- ").or_else(|| cur.strip_prefix("* ")) {
            items.push(item.trim().to_string());
            i += 1;
        } else {
            break;
        }
    }
    (items, i)
}

fn parse_md_paragraph(lines: &[&str], mut i: usize) -> (String, usize) {
    let mut para = Vec::new();
    while i < lines.len() {
        let cur = lines[i].trim();
        if cur.is_empty()
            || cur.starts_with("```")
            || cur.starts_with("# ")
            || cur.starts_with("## ")
            || cur.starts_with("### ")
            || cur.starts_with("- ")
            || cur.starts_with("* ")
        {
            break;
        }
        para.push(cur);
        i += 1;
    }
    (para.join(" "), i)
}

fn is_md_table_sep(line: &str) -> bool {
    line.starts_with('|')
        && line.contains('-')
        && line
            .chars()
            .all(|ch| matches!(ch, '|' | '-' | ':' | ' ' | '\t'))
}

fn split_md_table_row(line: &str) -> Vec<String> {
    line.trim()
        .trim_start_matches('|')
        .trim_end_matches('|')
        .split('|')
        .map(|cell| cell.trim().to_string())
        .collect()
}

fn parse_inline_runs(input: &str) -> Vec<InlineRun> {
    let mut out = Vec::new();
    let mut rest = input;
    let mut plain = String::new();
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix('`')
            && let Some(end) = after.find('`')
        {
            if !plain.is_empty() {
                out.push(InlineRun::Text(mem::take(&mut plain)));
            }
            out.push(InlineRun::Code(after[..end].to_string()));
            rest = &after[end + 1..];
            continue;
        }
        if let Some(after) = rest.strip_prefix("**")
            && let Some(end) = after.find("**")
        {
            if !plain.is_empty() {
                out.push(InlineRun::Text(mem::take(&mut plain)));
            }
            out.push(InlineRun::Strong(after[..end].to_string()));
            rest = &after[end + 2..];
            continue;
        }
        if let Some(after) = rest.strip_prefix('[')
            && let Some(mid) = after.find("](")
            && let Some(end) = after[mid + 2..].find(')')
        {
            if !plain.is_empty() {
                out.push(InlineRun::Text(mem::take(&mut plain)));
            }
            let raw_label = &after[..mid];
            let (label, code_label) =
                if raw_label.starts_with('`') && raw_label.ends_with('`') && raw_label.len() >= 2 {
                    (raw_label[1..raw_label.len() - 1].to_string(), true)
                } else {
                    (raw_label.to_string(), false)
                };
            let href = after[mid + 2..mid + 2 + end].to_string();
            out.push(InlineRun::Link {
                label,
                code_label,
                href,
            });
            rest = &after[mid + 2 + end + 1..];
            continue;
        }
        let ch = rest.chars().next().unwrap();
        plain.push(ch);
        rest = &rest[ch.len_utf8()..];
    }
    if !plain.is_empty() {
        out.push(InlineRun::Text(plain));
    }
    out
}

#[component]
fn MarkdownInline(text: String) -> Element {
    let runs = parse_inline_runs(&text);
    rsx! {
        for run in runs {
            match run {
                InlineRun::Text(s) => rsx! { "{s}" },
                InlineRun::Code(c) => rsx! {
                    code { class: "rounded-md border border-border/80 bg-text/[0.05] px-1.5 py-0.5 font-mono text-[0.85em] font-medium text-text", "{c}" }
                },
                InlineRun::Strong(s) => rsx! {
                    strong { class: "font-semibold text-text", "{s}" }
                },
                InlineRun::Link { label, code_label, href } => {
                    let is_external = href.starts_with("http://") || href.starts_with("https://");
                    let resolved = if is_external { href } else { localize_href(&href) };
                    rsx! {
                        a {
                            class: "font-medium text-link underline decoration-link/40 underline-offset-2 hover:text-link-hover",
                            href: "{resolved}",
                            target: if is_external { Some("_blank") } else { None },
                            rel: if is_external { Some("noopener noreferrer") } else { None },
                            if code_label {
                                code { class: "font-mono text-[0.9em]", "{label}" }
                            } else {
                                "{label}"
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn MarkdownContent(source: String, #[props(default = true)] skip_title: bool) -> Element {
    let blocks = parse_markdown_blocks(&source, skip_title);
    rsx! {
        div { class: "space-y-3",
            for block in blocks {
                match block {
                    MarkdownBlock::Heading { level, text } => {
                        if level <= 2 {
                            rsx! {
                                h3 { class: "pt-3 font-mono text-xs uppercase tracking-[0.12em] text-text-faint",
                                    MarkdownInline { text }
                                }
                            }
                        } else {
                            rsx! {
                                h4 { class: "pt-2 text-base font-semibold text-text",
                                    MarkdownInline { text }
                                }
                            }
                        }
                    }
                    MarkdownBlock::Paragraph(text) => rsx! {
                        p { class: "text-sm leading-relaxed text-text-muted",
                            MarkdownInline { text }
                        }
                    },
                    MarkdownBlock::BulletList(items) => rsx! {
                        ul { class: "list-disc space-y-1.5 pl-5 text-sm leading-relaxed text-text-muted",
                            for item in items {
                                li { MarkdownInline { text: item } }
                            }
                        }
                    },
                    MarkdownBlock::Table { headers, rows } => rsx! {
                        div { class: "overflow-x-auto rounded-xl border border-border",
                            table { class: "w-full border-collapse text-left text-xs sm:text-sm",
                                thead { class: "border-b border-border bg-surface/70 font-mono text-[11px] uppercase tracking-[0.08em] text-text-faint",
                                    tr {
                                        for header in headers {
                                            th { class: "px-3.5 py-2 font-medium", "{header}" }
                                        }
                                    }
                                }
                                tbody { class: "divide-y divide-border",
                                    for row in rows {
                                        tr { class: "bg-bg/40",
                                            for cell in row {
                                                td { class: "px-3.5 py-2 text-xs text-text-muted",
                                                    MarkdownInline { text: cell }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    },
                    MarkdownBlock::CodeFence { lang, code } => {
                        let label = if lang.is_empty() {
                            "Code".to_string()
                        } else {
                            lang.clone()
                        };
                        rsx! {
                            CodeBlock {
                                label,
                                lang,
                                code,
                                toast: t("toast-code-copied").to_string(),
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlight_rust_returns_markup() {
        let html = highlight_code("rust", "pub fn x() {}");
        assert!(html.contains("span"));
        assert!(!html.is_empty());
    }

    #[test]
    fn highlight_shell_adds_unselectable_prompt_prefix_to_commands_only() {
        let html = highlight_code("bash", "# comment\nvmux new my_app\n");
        assert_eq!(html.matches("$ </span>").count(), 1);
    }

    #[test]
    fn prehighlighted_table_covers_real_multi_language_snippets_and_app_tsx() {
        let app_tsx =
            include_str!("../../packages/vmux-js/examples/react-vite/src/App.tsx").trim_end();
        let todo_rs = include_str!("../../examples/tests/sdk_docs/todo.rs").trim_end();
        for (lang, sample) in [
            ("tsx", app_tsx),
            ("rust", todo_rs),
            ("sh", "vmux new my_app\nvmux serve --root my_app"),
            (
                "toml",
                "[dependencies]\ndioxus = \"0.7\"\nvmux_ui = \"0.0.35\"",
            ),
            (
                "css",
                "@import \"vmux_ui/assets/theme.css\";\n@import \"tailwindcss\";\n@source \"./src/**/*.rs\";",
            ),
        ] {
            let html = lookup_prehighlighted(lang, sample)
                .unwrap_or_else(|| panic!("missing pre-highlighted entry for {lang}"));
            assert!(
                html.contains("syn-keyword")
                    || html.contains("syn-storage")
                    || html.contains("syn-string")
                    || html.contains("syn-entity")
                    || html.contains("syn-support")
                    || html.contains("syn-variable"),
                "{lang} pre-highlighted entry lacks syntax tokens: {html}"
            );
        }
    }
}
