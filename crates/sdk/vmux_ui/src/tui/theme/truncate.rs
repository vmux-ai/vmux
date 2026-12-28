use super::Theme;

impl Theme {
    pub fn truncate_start_ellipsis(text: &str, max_width: usize) -> String {
        if Self::display_width(text) <= max_width {
            return text.to_owned();
        }
        if max_width == 0 {
            return String::new();
        }
        if max_width == 1 {
            return "…".to_owned();
        }
        let plain = Self::strip_ansi(text);
        let limit = max_width - 1;
        let mut kept = Vec::new();
        let mut width = 0usize;
        for ch in plain.chars().rev() {
            let w = Self::char_width(ch);
            if width + w > limit {
                break;
            }
            kept.push(ch);
            width += w;
        }
        kept.reverse();
        let mut out = String::with_capacity(kept.len() + 3);
        out.push('…');
        for ch in kept {
            out.push(ch);
        }
        out
    }

    pub fn truncate_ellipsis(text: &str, max_width: usize) -> String {
        if max_width == 0 {
            return String::new();
        }
        if Self::display_width(text) <= max_width {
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
            let w = Self::char_width(ch);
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
