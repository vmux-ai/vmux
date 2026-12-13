use dioxus::prelude::*;

const SQL_KEYWORDS: &[&str] = &[
    "SELECT", "FROM", "WHERE", "ORDER", "BY", "ASC", "DESC", "GROUP", "HAVING", "LIMIT", "OFFSET",
    "WITH", "AS", "VALUES", "JOIN", "INNER", "LEFT", "RIGHT", "OUTER", "FULL", "CROSS", "ON",
    "AND", "OR", "NOT", "IN", "IS", "NULL", "TRUE", "FALSE", "CASE", "WHEN", "THEN", "ELSE", "END",
    "DISTINCT", "UNION", "ALL", "CREATE", "TABLE", "INDEX", "VIEW", "INSERT", "INTO", "UPDATE",
    "SET", "DELETE", "DROP", "ALTER", "LIKE", "BETWEEN", "EXISTS", "COUNT", "SUM", "AVG", "MIN",
    "MAX",
];

#[component]
pub(super) fn SqlHighlightView(query: String) -> Element {
    let chars: Vec<char> = query.chars().collect();
    let len = chars.len();
    let mut i = 0usize;
    let mut tokens: Vec<(&'static str, String)> = Vec::new();
    while i < len {
        let Some(&ch) = chars.get(i) else {
            break;
        };
        if ch == '-' && chars.get(i + 1) == Some(&'-') {
            let mut buf = String::new();
            while let Some(&next) = chars.get(i).filter(|c| **c != '\n') {
                buf.push(next);
                i += 1;
            }
            tokens.push(("text-muted-foreground", buf));
        } else if ch == '\'' {
            let mut buf = String::from('\'');
            i += 1;
            while let Some(&next) = chars.get(i) {
                buf.push(next);
                i += 1;
                if next == '\'' {
                    if chars.get(i) == Some(&'\'') {
                        buf.push('\'');
                        i += 1;
                    } else {
                        break;
                    }
                }
            }
            tokens.push(("text-success", buf));
        } else if ch.is_ascii_digit() {
            let mut buf = String::new();
            while let Some(&next) = chars.get(i).filter(|c| c.is_ascii_digit() || **c == '.') {
                buf.push(next);
                i += 1;
            }
            tokens.push(("text-info", buf));
        } else if ch.is_ascii_alphabetic() || ch == '_' {
            let mut buf = String::new();
            while let Some(&next) = chars
                .get(i)
                .filter(|c| c.is_ascii_alphanumeric() || **c == '_')
            {
                buf.push(next);
                i += 1;
            }
            let upper = buf.to_ascii_uppercase();
            let cls = if SQL_KEYWORDS.contains(&upper.as_str()) {
                "font-semibold text-primary"
            } else {
                "text-foreground"
            };
            tokens.push((cls, buf));
        } else if ch.is_ascii_whitespace() {
            let mut buf = String::new();
            while let Some(&next) = chars.get(i).filter(|c| c.is_ascii_whitespace()) {
                buf.push(next);
                i += 1;
            }
            tokens.push(("", buf));
        } else if matches!(
            ch,
            '(' | ')' | ',' | ';' | '=' | '<' | '>' | '*' | '+' | '/'
        ) {
            tokens.push(("text-muted-foreground", ch.to_string()));
            i += 1;
        } else {
            tokens.push(("text-foreground", ch.to_string()));
            i += 1;
        }
    }
    if query.ends_with('\n') {
        tokens.push(("", " ".to_string()));
    }
    rsx! {
        pre {
            "aria-hidden": "true",
            class: "pointer-events-none absolute inset-0 overflow-hidden whitespace-pre-wrap break-words p-3 font-mono text-xs leading-relaxed text-foreground",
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
