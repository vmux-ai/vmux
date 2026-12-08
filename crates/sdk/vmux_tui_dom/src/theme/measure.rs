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
        let code = ch as u32;
        if matches!(
            code,
            0x00AD
                | 0x0300..=0x036F
                | 0x1AB0..=0x1AFF
                | 0x1DC0..=0x1DFF
                | 0x200B..=0x200F
                | 0x202A..=0x202E
                | 0x2060..=0x206F
                | 0x20D0..=0x20FF
                | 0xFE00..=0xFE0F
                | 0xFE20..=0xFE2F
                | 0xFEFF
                | 0xE0100..=0xE01EF
        ) {
            return 0;
        }
        if matches!(
            code,
            0x1100..=0x115F
                | 0x2E80..=0x303E
                | 0x3040..=0xA4CF
                | 0xAC00..=0xD7A3
                | 0xF900..=0xFAFF
                | 0xFE10..=0xFE19
                | 0xFE30..=0xFE6F
                | 0xFF00..=0xFF60
                | 0xFFE0..=0xFFE6
                | 0x1F300..=0x1FAFF
        ) {
            return 2;
        }
        1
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
