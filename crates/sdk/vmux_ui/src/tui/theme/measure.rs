use super::Theme;

impl Theme {
    pub fn display_width(text: &str) -> usize {
        let mut width = 0usize;
        let mut chars = text.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch == '\x1b' && chars.peek() == Some(&'[') {
                chars.next();
                for esc in chars.by_ref() {
                    if ('\x40'..='\x7e').contains(&esc) {
                        break;
                    }
                }
                continue;
            }
            width += Self::char_width(ch);
        }
        width
    }

    pub fn char_width(ch: char) -> usize {
        if ch.is_control() {
            return 0;
        }
        unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0)
    }

    pub(super) fn strip_ansi(text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut chars = text.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch == '\x1b' && chars.peek() == Some(&'[') {
                chars.next();
                for esc in chars.by_ref() {
                    if ('\x40'..='\x7e').contains(&esc) {
                        break;
                    }
                }
                continue;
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
    fn char_width_matches_unicode_width_for_wide_emoji_and_cjk_ext() {
        for ch in ['✅', '❌', '✨', '⚡', '⭐', '⏳', '☕', '𠮷', 'あ'] {
            assert_eq!(Theme::char_width(ch), 2, "expected width 2 for {ch:?}");
        }
        assert_eq!(Theme::char_width('a'), 1);
        assert_eq!(Theme::char_width('\n'), 0);
    }
}
