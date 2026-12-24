use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use syntect::parsing::{ParseState, ScopeStack, SyntaxSet};
use syntect::util::LinesWithEndings;

const INCLUDED_CODE_FILES: &[(&str, &str)] = &[
    ("rust", "../examples/tests/sdk_docs/todo.rs"),
    ("rust", "../examples/tests/sdk_docs/client_desktop.rs"),
    ("rust", "../examples/tests/sdk_docs/client_web.rs"),
    ("rust", "../examples/tests/sdk_docs/client_tui.rs"),
    ("rust", "../examples/tests/sdk_docs/client_mobile.rs"),
    ("rust", "../examples/tests/sdk_docs/client_service.rs"),
    ("tsx", "../packages/vmux-js/examples/react-vite/src/App.tsx"),
    ("rust", "../examples/tests/sdk_docs/quickstart_desktop.rs"),
    (
        "rust",
        "../examples/tests/sdk_docs/quickstart_desktop/counter.rs",
    ),
    (
        "rust",
        "../examples/tests/sdk_docs/quickstart_desktop/view.rs",
    ),
    ("rust", "../examples/tests/sdk_docs/quickstart_js.rs"),
    ("rust", "../examples/tests/sdk_docs/state_and_events_ui.rs"),
];

const NAMED_CONST_SOURCES: &[(&str, &[(&str, &str)])] = &[
    ("src/landing.rs", &[("CLI_SNIPPET", "sh")]),
    (
        "src/sdk/tracks.rs",
        &[
            ("RUST_QS_CMD", "bash"),
            ("RUST_QS_CARGO", "toml"),
            ("JS_QS_CMD", "bash"),
            ("JS_QS_CARGO", "toml"),
            ("JS_QS_UI", "tsx"),
            ("HOST_UI_REACT", "tsx"),
            ("HOST_UI_VANILLA", "js"),
        ],
    ),
    (
        "src/ui_catalog.rs",
        &[
            ("CODE_QUICKSTART_CARGO", "toml"),
            ("CODE_QUICKSTART_VMUX", "toml"),
            ("CODE_QUICKSTART_CSS", "css"),
            ("CODE_STORY_RON", "ron"),
            ("CODE_THEME_RUST", "rust"),
            ("CODE_THEME_CSS", "css"),
        ],
    ),
];

const UI_CATALOG_RUST_SOURCES: &[&str] = &[
    "src/ui_catalog/primitives.rs",
    "src/ui_catalog/forms.rs",
    "src/ui_catalog/overlays.rs",
    "src/ui_catalog/navigation.rs",
    "src/ui_catalog/parity.rs",
    "src/ui_catalog/extended.rs",
    "src/ui_catalog/data.rs",
];

pub fn generate_highlights(manifest_dir: &Path, out_dir: &Path) {
    let mut snippets: Vec<(String, String)> = Vec::new();

    for rel_dir in ["content/sdk", "content/features", "content/use-cases"] {
        let dir = manifest_dir.join(rel_dir);
        println!("cargo:rerun-if-changed={}", dir.display());
        collect_mdx_code_fences(&dir, &mut snippets);
    }

    for &(lang, rel_path) in INCLUDED_CODE_FILES {
        let path = manifest_dir.join(rel_path);
        println!("cargo:rerun-if-changed={}", path.display());
        let raw = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
        snippets.push((lang.to_string(), raw.trim_end().to_string()));
    }

    for &(rel_path, entries) in NAMED_CONST_SOURCES {
        let path = manifest_dir.join(rel_path);
        println!("cargo:rerun-if-changed={}", path.display());
        let raw = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
        let consts = extract_const_strings(&raw);
        for &(name, lang) in entries {
            let code = consts
                .get(name)
                .unwrap_or_else(|| panic!("missing const {name} in {rel_path}"));
            snippets.push((lang.to_string(), code.clone()));
        }
    }

    for &rel_path in UI_CATALOG_RUST_SOURCES {
        let path = manifest_dir.join(rel_path);
        println!("cargo:rerun-if-changed={}", path.display());
        let raw = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
        let consts = extract_const_strings(&raw);
        let mut count = 0usize;
        for (name, code) in consts {
            if name.starts_with("CODE_") {
                snippets.push(("rust".to_string(), code));
                count += 1;
            }
        }
        assert!(count > 0, "expected CODE_* constants in {rel_path}");
    }

    let syntaxes = two_face::syntax::extra_newlines();
    let mut table: BTreeMap<u128, (String, String, String)> = BTreeMap::new();
    for (lang, code) in snippets {
        let norm_lang = normalize_lang_token(&lang);
        let key = snippet_key(&norm_lang, &code);
        if let Some((existing_lang, existing_code, _)) = table.get(&key) {
            assert_eq!(
                (existing_lang.as_str(), existing_code.as_str()),
                (norm_lang.as_str(), code.as_str()),
                "highlight key collision for {norm_lang}"
            );
            continue;
        }
        let html = render_highlighted_code(&syntaxes, &norm_lang, &code);
        table.insert(key, (norm_lang, code, html));
    }

    let mut out = String::from("pub const PREHIGHLIGHTED: &[(u128, &str)] = &[\n");
    for (key, (_, _, html)) in &table {
        out.push_str(&format!("    ({key:#034x}, {html:?}),\n"));
    }
    out.push_str("];\n");

    fs::write(out_dir.join("generated_highlights.rs"), out).expect("write generated_highlights.rs");
}

fn collect_mdx_code_fences(dir: &Path, out: &mut Vec<(String, String)>) {
    let Ok(read) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = read
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().and_then(|e| e.to_str()) == Some("mdx"))
        .collect();
    paths.sort();
    for path in paths {
        println!("cargo:rerun-if-changed={}", path.display());
        let raw = fs::read_to_string(&path).unwrap_or_default();
        let normalized = raw.replace("\r\n", "\n");
        let body = if let Some(rest) = normalized.strip_prefix("---\n") {
            rest.split_once("\n---\n")
                .map(|(_, b)| b)
                .unwrap_or(&normalized)
        } else {
            &normalized
        };
        let lines: Vec<&str> = body.lines().collect();
        let mut i = 0usize;
        while i < lines.len() {
            if let Some(info) = lines[i].trim().strip_prefix("```") {
                let lang = info.split_whitespace().next().unwrap_or("");
                i += 1;
                let mut code_lines = Vec::new();
                while i < lines.len() && lines[i].trim() != "```" {
                    code_lines.push(lines[i]);
                    i += 1;
                }
                out.push((lang.to_string(), code_lines.join("\n")));
            }
            i += 1;
        }
    }
}

fn extract_const_strings(src: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let bytes = src.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\'' {
            if let Some(next) = skip_char_literal(src, i) {
                i = next;
                continue;
            }
        } else if bytes[i] == b'"' {
            if let Some((_, next)) = parse_quoted_string(src, i) {
                i = next;
                continue;
            }
        } else if bytes[i] == b'r'
            && i + 1 < bytes.len()
            && (bytes[i + 1] == b'"' || bytes[i + 1] == b'#')
            && (i == 0 || !is_ident_char(bytes[i - 1]))
            && let Some((_, next)) = parse_raw_string(src, i)
        {
            i = next;
            continue;
        }
        if src[i..].starts_with("const ")
            && (i == 0 || !is_ident_char(bytes[i - 1]))
            && let Some((name, val, next)) = parse_const_str_decl(src, i + 6)
        {
            map.insert(name, val);
            i = next;
            continue;
        }
        i += 1;
    }
    map
}

fn skip_char_literal(src: &str, start: usize) -> Option<usize> {
    let bytes = src.as_bytes();
    let rest = src.get(start + 1..)?;
    if rest.starts_with('\\') {
        let mut idx = start + 2;
        if idx < bytes.len() {
            idx += 1;
        }
        if bytes.get(idx) == Some(&b'\'') {
            return Some(idx + 1);
        }
        return None;
    }
    let ch = rest.chars().next()?;
    let end = start + 1 + ch.len_utf8();
    if bytes.get(end) == Some(&b'\'') {
        Some(end + 1)
    } else {
        None
    }
}

fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn skip_ws(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

fn parse_const_str_decl(src: &str, start: usize) -> Option<(String, String, usize)> {
    let bytes = src.as_bytes();
    let mut i = skip_ws(bytes, start);
    let name_start = i;
    while i < bytes.len() && is_ident_char(bytes[i]) {
        i += 1;
    }
    if i == name_start {
        return None;
    }
    let name = src[name_start..i].to_string();
    i = skip_ws(bytes, i);
    if !src[i..].starts_with(':') {
        return None;
    }
    i = skip_ws(bytes, i + 1);
    if !src[i..].starts_with("&str") {
        return None;
    }
    i = skip_ws(bytes, i + 4);
    if !src[i..].starts_with('=') {
        return None;
    }
    i = skip_ws(bytes, i + 1);
    let (val, next) = if src[i..].starts_with('"') {
        parse_quoted_string(src, i)?
    } else if src[i..].starts_with('r') {
        parse_raw_string(src, i)?
    } else {
        return None;
    };
    Some((name, val, next))
}

fn parse_quoted_string(src: &str, start: usize) -> Option<(String, usize)> {
    let bytes = src.as_bytes();
    if bytes.get(start) != Some(&b'"') {
        return None;
    }
    let mut i = start + 1;
    let mut out = String::new();
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 1;
            if i >= bytes.len() {
                return None;
            }
            match bytes[i] {
                b'n' => out.push('\n'),
                b'r' => out.push('\r'),
                b't' => out.push('\t'),
                b'\\' => out.push('\\'),
                b'"' => out.push('"'),
                b'\'' => out.push('\''),
                b'0' => out.push('\0'),
                b'\n' => {
                    while i + 1 < bytes.len() && matches!(bytes[i + 1], b' ' | b'\t') {
                        i += 1;
                    }
                }
                other => out.push(char::from(other)),
            }
            i += 1;
            continue;
        }
        if bytes[i] == b'"' {
            return Some((out, i + 1));
        }
        let ch = src[i..].chars().next()?;
        out.push(ch);
        i += ch.len_utf8();
    }
    None
}

fn parse_raw_string(src: &str, start: usize) -> Option<(String, usize)> {
    let bytes = src.as_bytes();
    if bytes.get(start) != Some(&b'r') {
        return None;
    }
    let mut i = start + 1;
    let mut hashes = 0usize;
    while i < bytes.len() && bytes[i] == b'#' {
        hashes += 1;
        i += 1;
    }
    if bytes.get(i) != Some(&b'"') {
        return None;
    }
    i += 1;
    let content_start = i;
    let mut closing = String::with_capacity(1 + hashes);
    closing.push('"');
    for _ in 0..hashes {
        closing.push('#');
    }
    let rel_end = src[content_start..].find(&closing)?;
    let content_end = content_start + rel_end;
    Some((
        src[content_start..content_end].to_string(),
        content_end + closing.len(),
    ))
}

fn normalize_lang_token(lang: &str) -> String {
    lang.split([' ', '\t', ','])
        .next()
        .unwrap_or(lang)
        .to_ascii_lowercase()
}

fn snippet_key(lang: &str, code: &str) -> u128 {
    let mut hash: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    for b in lang.bytes() {
        hash ^= u128::from(b);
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

fn resolve_syntax_token(token: &str) -> &str {
    match token {
        "ron" => "rs",
        "mjs" | "cjs" => "js",
        _ => token,
    }
}

fn escape_html_into(out: &mut String, s: &str) {
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
}

fn scope_css_class(stack: &ScopeStack) -> Option<&'static str> {
    for scope in stack.as_slice().iter().rev() {
        let mut best: Option<(u8, &'static str)> = None;
        for atom in scope.build_string().split('.') {
            let candidate = match atom {
                "comment" => Some((1, "syn-comment")),
                "keyword" => Some((2, "syn-keyword")),
                "storage" => Some((2, "syn-storage")),
                "string" => Some((3, "syn-string")),
                "constant" => Some((4, "syn-constant")),
                "entity" => Some((5, "syn-entity")),
                "support" => Some((5, "syn-support")),
                "tag" => Some((6, "syn-tag")),
                "attribute-name" => Some((7, "syn-attribute-name")),
                "variable" => Some((8, "syn-variable")),
                "punctuation" => Some((9, "syn-punctuation")),
                _ => None,
            };
            if let Some((rank, cls)) = candidate
                && best.is_none_or(|(prev, _)| rank >= prev)
            {
                best = Some((rank, cls));
            }
        }
        if let Some((_, cls)) = best {
            return Some(cls);
        }
    }
    None
}

fn push_styled_slice(
    out: &mut String,
    slice: &str,
    stack: &ScopeStack,
    active_class: &mut Option<&'static str>,
) {
    let cls = if slice.trim().is_empty() {
        None
    } else {
        scope_css_class(stack)
    };
    if cls != *active_class {
        if active_class.is_some() {
            out.push_str("</span>");
        }
        if let Some(next_cls) = cls {
            out.push_str("<span class=\"");
            out.push_str(next_cls);
            out.push_str("\">");
        }
        *active_class = cls;
    }
    escape_html_into(out, slice);
}

fn highlight_line(
    out: &mut String,
    syntaxes: &SyntaxSet,
    state: &mut ParseState,
    stack: &mut ScopeStack,
    line: &str,
) -> Result<(), ()> {
    let ops = state.parse_line(line, syntaxes).map_err(|_| ())?;
    let mut prev_pos = 0usize;
    let mut active_class: Option<&'static str> = None;
    for (pos, op) in ops {
        if pos > prev_pos {
            push_styled_slice(out, &line[prev_pos..pos], stack, &mut active_class);
            prev_pos = pos;
        }
        stack.apply(&op).map_err(|_| ())?;
    }
    if prev_pos < line.len() {
        push_styled_slice(out, &line[prev_pos..], stack, &mut active_class);
    }
    if active_class.is_some() {
        out.push_str("</span>");
    }
    Ok(())
}

fn render_highlighted_code(syntaxes: &SyntaxSet, token: &str, code: &str) -> String {
    let is_shell = matches!(token, "bash" | "sh" | "zsh" | "shell");
    let mapped = resolve_syntax_token(token);
    let syntax = syntaxes
        .find_syntax_by_token(token)
        .or_else(|| syntaxes.find_syntax_by_token(mapped))
        .unwrap_or_else(|| syntaxes.find_syntax_plain_text());
    let mut out = String::with_capacity(code.len() * 2);
    if is_shell {
        for line in LinesWithEndings::from(code) {
            let trimmed = line.trim();
            if !trimmed.is_empty() && !trimmed.starts_with('#') && !trimmed.starts_with('$') {
                out.push_str("<span class=\"select-none text-white/40\">$ </span>");
            }
            let mut state = ParseState::new(syntax);
            let mut stack = ScopeStack::new();
            if highlight_line(&mut out, syntaxes, &mut state, &mut stack, line).is_err() {
                return escape_html(code);
            }
        }
        return out;
    }
    let mut state = ParseState::new(syntax);
    let mut stack = ScopeStack::new();
    for line in LinesWithEndings::from(code) {
        if highlight_line(&mut out, syntaxes, &mut state, &mut stack, line).is_err() {
            return escape_html(code);
        }
    }
    out
}
