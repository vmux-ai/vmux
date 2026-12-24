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
