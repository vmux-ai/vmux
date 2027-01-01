#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayWidth(pub usize);

impl From<&str> for DisplayWidth {
    fn from(text: &str) -> Self {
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
            width += Self::from(ch).0;
        }
        Self(width)
    }
}

impl From<&String> for DisplayWidth {
    fn from(text: &String) -> Self {
        Self::from(text.as_str())
    }
}

impl From<char> for DisplayWidth {
    fn from(ch: char) -> Self {
        if ch.is_control() {
            return Self(0);
        }
        Self(unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn char_width_matches_unicode_width_for_wide_emoji_and_cjk_ext() {
        for ch in ['✅', '❌', '✨', '⚡', '⭐', '⏳', '☕', '𠮷', 'あ'] {
            assert_eq!(DisplayWidth::from(ch).0, 2, "expected width 2 for {ch:?}");
        }
        assert_eq!(DisplayWidth::from('a').0, 1);
        assert_eq!(DisplayWidth::from('\n').0, 0);
    }
}
