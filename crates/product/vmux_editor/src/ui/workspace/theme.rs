pub(super) struct ThemeStyle<'a>(pub(super) &'a str);

impl From<ThemeStyle<'_>> for String {
    fn from(theme: ThemeStyle<'_>) -> Self {
        let mut out = String::with_capacity(theme.0.len());
        for ch in theme.0.chars() {
            if ch.is_control() {
                continue;
            }
            if ch == '\\' || ch == '"' {
                out.push('\\');
            }
            out.push(ch);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_css_string_neutralizes_quotes_backslashes_and_control_chars() {
        let raw = "JetBrains Mono\"; display:none; \\\n\r\t--x:\"";
        assert_eq!(
            String::from(ThemeStyle(raw)),
            r#"JetBrains Mono\"; display:none; \\--x:\""#
        );
    }
}
