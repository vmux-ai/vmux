use dioxus::prelude::*;

use crate::cn::cn;

const MAX_HIGHLIGHT_SPANS: usize = 128;
const SHELL_KEYWORDS: &[&str] = &[
    "if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case", "esac",
    "in", "function",
];
const SHELL_PREFIXES: &[&str] = &["command", "env", "exec", "sudo", "time", "xargs"];

#[component]
pub fn ShellCode(
    source: String,
    #[props(default)] inline: bool,
    #[props(default)] class: String,
) -> Element {
    let wrapping = if inline {
        "whitespace-nowrap"
    } else {
        "whitespace-pre-wrap break-words"
    };
    let class = cn([
        "font-mono text-ui-xs leading-relaxed",
        wrapping,
        class.as_str(),
    ]);
    let syntax = ShellSyntax::from(source.as_str());
    rsx! {
        code { class,
            for (index, span) in syntax.0.into_iter().enumerate() {
                span { key: "{index}", class: <&str>::from(span.tone), "{span.text}" }
            }
        }
    }
}

struct ShellSyntax(Vec<ShellSpan>);

impl From<&str> for ShellSyntax {
    fn from(source: &str) -> Self {
        Self(
            ShellScanner {
                source,
                index: 0,
                expects_command: true,
                emitted: 0,
            }
            .collect(),
        )
    }
}

struct ShellScanner<'a> {
    source: &'a str,
    index: usize,
    expects_command: bool,
    emitted: usize,
}

impl Iterator for ShellScanner<'_> {
    type Item = ShellSpan;

    fn next(&mut self) -> Option<Self::Item> {
        let src = self.source;
        let rest = src.get(self.index..).filter(|s| !s.is_empty())?;
        if self.emitted >= MAX_HIGHLIGHT_SPANS {
            self.index = src.len();
            self.emitted += 1;
            return Some(ShellSpan {
                text: rest.to_string(),
                tone: ShellTone::Plain,
            });
        }
        let is_op = |c: char| matches!(c, '|' | '&' | ';' | '<' | '>');
        let scan = |start: usize, pred: &dyn Fn(char) -> bool| -> usize {
            src.get(start..)
                .unwrap_or_default()
                .char_indices()
                .find(|(_, ch)| !pred(*ch))
                .map_or(src.len(), |(offset, _)| start + offset)
        };
        let start = self.index;
        let ch = rest.chars().next().unwrap_or_default();
        let (end, tone) = if ch.is_whitespace() {
            let end = scan(start, &char::is_whitespace);
            self.expects_command |= src.get(start..end).is_some_and(|s| s.contains('\n'));
            (end, ShellTone::Plain)
        } else if ch == '#'
            && src
                .get(..start)
                .and_then(|s| s.chars().next_back())
                .is_none_or(|prev| prev.is_whitespace() || is_op(prev))
        {
            (
                rest.find('\n').map_or(src.len(), |o| start + o),
                ShellTone::Comment,
            )
        } else if matches!(ch, '\'' | '"' | '`') {
            let content = start + ch.len_utf8();
            let (mut escaped, mut end) = (false, src.len());
            for (offset, c) in src.get(content..).unwrap_or_default().char_indices() {
                if escaped {
                    escaped = false;
                } else if ch != '\'' && c == '\\' {
                    escaped = true;
                } else if c == ch {
                    end = content + offset + c.len_utf8();
                    break;
                }
            }
            self.expects_command = false;
            (end, ShellTone::String)
        } else if ch == '$' {
            let content = start + 1;
            let tail = src.get(content..).unwrap_or_default();
            let end = if tail.starts_with('{') {
                tail.find('}').map_or(src.len(), |o| content + o + 1)
            } else {
                scan(content, &|c| c.is_ascii_alphanumeric() || c == '_').max(content)
            };
            self.expects_command = false;
            (end, ShellTone::Variable)
        } else if is_op(ch) {
            let end = scan(start, &is_op);
            self.expects_command |= src
                .get(start..end)
                .is_some_and(|s| s.contains(['|', '&', ';']));
            (end, ShellTone::Operator)
        } else {
            let end = scan(start, &|c| {
                !c.is_whitespace() && !is_op(c) && !matches!(c, '\'' | '"' | '`' | '$')
            });
            let word = src.get(start..end).unwrap_or_default();
            let tone = ShellTone::from((word, self.expects_command));
            if tone != ShellTone::Variable {
                self.expects_command = SHELL_PREFIXES.contains(&word);
            }
            (end, tone)
        };
        self.index = end;
        self.emitted += 1;
        Some(ShellSpan {
            text: src.get(start..end).unwrap_or_default().to_string(),
            tone,
        })
    }
}

struct ShellSpan {
    text: String,
    tone: ShellTone,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ShellTone {
    Plain,
    Command,
    Keyword,
    Option,
    String,
    Variable,
    Operator,
    Number,
    Comment,
}

impl From<(&str, bool)> for ShellTone {
    fn from((word, expects_command): (&str, bool)) -> Self {
        let assignment = word.split_once('=').is_some_and(|(name, _)| {
            !name.is_empty()
                && name
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
        });
        if assignment {
            Self::Variable
        } else if SHELL_KEYWORDS.contains(&word) {
            Self::Keyword
        } else if word.starts_with('-') {
            Self::Option
        } else if expects_command {
            Self::Command
        } else if word.parse::<f64>().is_ok() {
            Self::Number
        } else {
            Self::Plain
        }
    }
}

impl From<ShellTone> for &'static str {
    fn from(value: ShellTone) -> Self {
        match value {
            ShellTone::Plain => "text-foreground-secondary",
            ShellTone::Command => "font-medium text-[var(--syntax-shell-command)]",
            ShellTone::Keyword => "text-[var(--syntax-shell-keyword)]",
            ShellTone::Option => "text-[var(--syntax-shell-option)]",
            ShellTone::String => "text-[var(--syntax-shell-string)]",
            ShellTone::Variable => "text-[var(--syntax-shell-variable)]",
            ShellTone::Operator => "text-[var(--syntax-shell-operator)]",
            ShellTone::Number => "text-[var(--syntax-shell-number)]",
            ShellTone::Comment => "text-[var(--syntax-shell-comment)]",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_syntax_preserves_source_and_classifies_common_tokens() {
        let source = "TOKEN=value cargo test --lib | sed 's/a/b/' # done";
        let syntax = ShellSyntax::from(source);
        assert_eq!(
            syntax
                .0
                .iter()
                .map(|span| span.text.as_str())
                .collect::<String>(),
            source
        );
        assert!(syntax.0.iter().any(|span| span.tone == ShellTone::Variable));
        assert!(syntax.0.iter().any(|span| span.tone == ShellTone::Command));
        assert!(syntax.0.iter().any(|span| span.tone == ShellTone::Option));
        assert!(syntax.0.iter().any(|span| span.tone == ShellTone::Operator));
        assert!(syntax.0.iter().any(|span| span.tone == ShellTone::String));
        assert!(syntax.0.iter().any(|span| span.tone == ShellTone::Comment));
    }

    #[test]
    fn shell_syntax_caps_rendered_spans_without_losing_source() {
        let source = (0..1_000)
            .map(|index| format!("word{index}"))
            .collect::<Vec<_>>()
            .join(" ");
        let syntax = ShellSyntax::from(source.as_str());

        assert!(syntax.0.len() <= MAX_HIGHLIGHT_SPANS + 1);
        assert_eq!(
            syntax
                .0
                .iter()
                .map(|span| span.text.as_str())
                .collect::<String>(),
            source
        );
    }
}
