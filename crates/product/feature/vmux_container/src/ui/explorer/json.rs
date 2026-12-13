use dioxus::prelude::*;

#[component]
pub(super) fn JsonBodyView(body: String) -> Element {
    let trimmed = body.trim();
    let is_json = (trimmed.starts_with('{') || trimmed.starts_with('['))
        && serde_json::from_str::<serde_json::Value>(trimmed).is_ok();
    if !is_json {
        return rsx! {
            pre { class: "min-h-0 flex-1 overflow-auto p-3 font-mono text-xs leading-relaxed text-foreground",
                "{body}"
            }
        };
    }
    let chars: Vec<char> = body.chars().collect();
    let len = chars.len();
    let mut i = 0usize;
    let mut tokens: Vec<(&'static str, String)> = Vec::new();
    while i < len {
        let Some(&ch) = chars.get(i) else {
            break;
        };
        if ch.is_ascii_whitespace() {
            let mut buf = String::new();
            while let Some(&next) = chars.get(i).filter(|c| c.is_ascii_whitespace()) {
                buf.push(next);
                i += 1;
            }
            tokens.push(("", buf));
        } else if ch == '"' {
            let mut buf = String::from('"');
            i += 1;
            while let Some(&next) = chars.get(i) {
                buf.push(next);
                i += 1;
                if next == '\\' {
                    if let Some(&escaped) = chars.get(i) {
                        buf.push(escaped);
                        i += 1;
                    }
                } else if next == '"' {
                    break;
                }
            }
            let mut look = i;
            while chars.get(look).is_some_and(|c| c.is_ascii_whitespace()) {
                look += 1;
            }
            let cls = if chars.get(look) == Some(&':') {
                "text-primary"
            } else {
                "text-success"
            };
            tokens.push((cls, buf));
        } else if ch == '-' || ch.is_ascii_digit() {
            let mut buf = String::new();
            while let Some(&next) = chars
                .get(i)
                .filter(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-'))
            {
                buf.push(next);
                i += 1;
            }
            tokens.push(("text-info", buf));
        } else if ch.is_ascii_alphabetic() {
            let mut buf = String::new();
            while let Some(&next) = chars.get(i).filter(|c| c.is_ascii_alphabetic()) {
                buf.push(next);
                i += 1;
            }
            let cls = if matches!(buf.as_str(), "true" | "false" | "null") {
                "text-warning"
            } else {
                "text-foreground"
            };
            tokens.push((cls, buf));
        } else if matches!(ch, '{' | '}' | '[' | ']' | ':' | ',') {
            tokens.push(("text-muted-foreground", ch.to_string()));
            i += 1;
        } else {
            tokens.push(("text-foreground", ch.to_string()));
            i += 1;
        }
    }
    rsx! {
        pre { class: "min-h-0 flex-1 overflow-auto p-3 font-mono text-xs leading-relaxed text-foreground",
            for (idx, (cls, text)) in tokens.into_iter().enumerate() {
                if cls.is_empty() {
                    "{text}"
                } else {
                    span { key: "{idx}", class: "{cls}", "{text}" }
                }
            }
        }
    }
}
