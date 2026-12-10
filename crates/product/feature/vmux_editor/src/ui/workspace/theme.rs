pub(super) struct ThemeStyle<'a>(pub(super) &'a str);

impl ThemeStyle<'_> {
    pub(super) fn escape_css_string(self) -> String {
        let mut out = String::with_capacity(self.0.len());
        for ch in self.0.chars() {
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
            ThemeStyle(raw).escape_css_string(),
            r#"JetBrains Mono\"; display:none; \\--x:\""#
        );
    }
}
