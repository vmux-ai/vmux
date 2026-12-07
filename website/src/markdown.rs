use std::sync::LazyLock;

use syntect::html::{ClassStyle, ClassedHTMLGenerator};
use syntect::parsing::SyntaxSet;
use syntect::util::LinesWithEndings;

static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(SyntaxSet::load_defaults_newlines);

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

pub fn highlight_code(lang: &str, code: &str) -> String {
    let token = lang.split([' ', '\t', ',']).next().unwrap_or(lang);
    let is_shell = matches!(token, "bash" | "sh" | "zsh" | "shell");
    let syntax = SYNTAXES
        .find_syntax_by_token(token)
        .unwrap_or_else(|| SYNTAXES.find_syntax_plain_text());
    let mut generator = ClassedHTMLGenerator::new_with_class_style(
        syntax,
        &SYNTAXES,
        ClassStyle::SpacedPrefixed { prefix: "syn-" },
    );
    let mut out = String::new();
    for line in LinesWithEndings::from(code) {
        if is_shell {
            let trimmed = line.trim();
            if !trimmed.is_empty() && !trimmed.starts_with('#') && !trimmed.starts_with('$') {
                out.push_str("<span class=\"select-none text-white/40\">$ </span>");
            }
        }
        let mut line_gen = ClassedHTMLGenerator::new_with_class_style(
            syntax,
            &SYNTAXES,
            ClassStyle::SpacedPrefixed { prefix: "syn-" },
        );
        if is_shell {
            if line_gen
                .parse_html_for_line_which_includes_newline(line)
                .is_err()
            {
                return escape_html(code);
            }
            out.push_str(&line_gen.finalize());
        } else if generator
            .parse_html_for_line_which_includes_newline(line)
            .is_err()
        {
            return escape_html(code);
        }
    }
    if is_shell { out } else { generator.finalize() }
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
}
