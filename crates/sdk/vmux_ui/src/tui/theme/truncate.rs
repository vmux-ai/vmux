use super::DisplayWidth;

#[derive(Clone, Copy, Debug)]
pub struct TruncatedText<'a>(pub &'a str, pub usize);

impl From<TruncatedText<'_>> for String {
    fn from(TruncatedText(text, max_width): TruncatedText<'_>) -> Self {
        if max_width == 0 {
            return String::new();
        }
        if DisplayWidth::from(text).0 <= max_width {
            return text.to_owned();
        }
        let limit = max_width.saturating_sub(1);
        let mut out = String::new();
        let mut width = 0usize;
        let mut in_ansi = false;
        let mut saw_ansi = false;
        let mut chars = text.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch == '\x1b' && chars.peek() == Some(&'[') {
                in_ansi = true;
                saw_ansi = true;
                out.push(ch);
                if let Some(bracket) = chars.next() {
                    out.push(bracket);
                }
                continue;
            }
            if in_ansi {
                out.push(ch);
                if ('\x40'..='\x7e').contains(&ch) {
                    in_ansi = false;
                }
                continue;
            }
            let w = DisplayWidth::from(ch).0;
            if width + w > limit {
                out.push('…');
                if saw_ansi {
                    out.push_str("\x1b[0m");
                }
                break;
            }
            out.push(ch);
            width += w;
        }
        out
    }
}
