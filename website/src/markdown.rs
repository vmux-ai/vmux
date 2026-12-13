use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use syntect::html::{ClassStyle, ClassedHTMLGenerator};
use syntect::parsing::SyntaxSet;
use syntect::util::LinesWithEndings;

static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(two_face::syntax::extra_newlines);
static HIGHLIGHT_CACHE: LazyLock<Mutex<HashMap<(String, String), String>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn resolve_syntax_token(token: &str) -> &str {
    match token.to_ascii_lowercase().as_str() {
        "ron" => "rs",
        "mjs" | "cjs" => "js",
        _ => token,
    }
}

pub fn highlight_code(lang: &str, code: &str) -> String {
    let key = (lang.to_owned(), code.to_owned());
    if let Ok(cache) = HIGHLIGHT_CACHE.lock()
        && let Some(cached) = cache.get(&key)
    {
        return cached.clone();
    }
    let rendered = render_highlighted_code(lang, code);
    if let Ok(mut cache) = HIGHLIGHT_CACHE.lock() {
        cache.insert(key, rendered.clone());
    }
    rendered
}

fn render_highlighted_code(lang: &str, code: &str) -> String {
    let token = lang.split([' ', '\t', ',']).next().unwrap_or(lang);
    let is_shell = matches!(token, "bash" | "sh" | "zsh" | "shell");
    let mapped = resolve_syntax_token(token);
    let syntax = SYNTAXES
        .find_syntax_by_token(token)
        .or_else(|| SYNTAXES.find_syntax_by_token(mapped))
        .unwrap_or_else(|| SYNTAXES.find_syntax_plain_text());
    if is_shell {
        let mut out = String::new();
        for line in LinesWithEndings::from(code) {
            let trimmed = line.trim();
            if !trimmed.is_empty() && !trimmed.starts_with('#') && !trimmed.starts_with('$') {
                out.push_str("<span class=\"select-none text-white/40\">$ </span>");
            }
            let mut line_gen = ClassedHTMLGenerator::new_with_class_style(
                syntax,
                &SYNTAXES,
                ClassStyle::SpacedPrefixed { prefix: "syn-" },
            );
            if line_gen
                .parse_html_for_line_which_includes_newline(line)
                .is_err()
            {
                return escape_html(code);
            }
            out.push_str(&line_gen.finalize());
        }
        return out;
    }
    let mut generator = ClassedHTMLGenerator::new_with_class_style(
        syntax,
        &SYNTAXES,
        ClassStyle::SpacedPrefixed { prefix: "syn-" },
    );
    for line in LinesWithEndings::from(code) {
        if generator
            .parse_html_for_line_which_includes_newline(line)
            .is_err()
        {
            return escape_html(code);
        }
    }
    generator.finalize()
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
    fn highlight_ts_tsx_js_ron_and_toml_emit_syntax_tokens() {
        for (lang, sample) in [
            (
                "tsx",
                "import { useUiState } from \"@vmux/sdk/react\";\nconst App = () => <button>Go</button>;",
            ),
            ("ts", "export const count: number = 42;"),
            ("js", "const client = createVmuxClient();"),
            ("ron", "(id: \"button\", controls: [\"disabled\"])"),
            ("toml", "[targets.desktop]\npackage = \"todo_app\""),
        ] {
            let html = highlight_code(lang, sample);
            assert!(
                html.contains("syn-keyword")
                    || html.contains("syn-storage")
                    || html.contains("syn-string"),
                "{lang} code was not syntax-highlighted: {html}"
            );
        }
    }
}
