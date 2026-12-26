#[derive(Clone, Copy)]
pub(crate) struct TextMeasure<'a>(pub(crate) &'a str);

impl TextMeasure<'_> {
    pub(crate) fn display_width(self) -> usize {
        let mut width = 0usize;
        let mut chars = self.0.chars().peekable();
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
            width += TextTitle::char_width(ch);
        }
        width
    }

    pub(crate) fn truncate_ellipsis(self, max_width: usize) -> String {
        if max_width == 0 {
            return String::new();
        }
        if self.display_width() <= max_width {
            return self.0.to_owned();
        }
        let limit = max_width.saturating_sub(1);
        let mut out = String::new();
        let mut width = 0usize;
        let mut in_ansi = false;
        let mut saw_ansi = false;
        let mut chars = self.0.chars().peekable();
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
            let w = TextTitle::char_width(ch);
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

#[derive(Clone, Copy)]
pub(crate) struct TextTitle<'a>(pub(crate) &'a str);

impl TextTitle<'_> {
    pub(crate) fn char_width(ch: char) -> usize {
        if ch.is_control() {
            return 0;
        }
        unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0)
    }

    pub(crate) fn fit_title(self, max_width: usize) -> String {
        if max_width == 0 {
            return String::new();
        }
        if TextMeasure(self.0).display_width() <= max_width {
            return self.0.to_owned();
        }
        if self.0.contains('/') {
            let segments: Vec<&str> = self.0.split('/').filter(|seg| !seg.is_empty()).collect();
            if !segments.is_empty() {
                let mut kept: Vec<&str> = Vec::new();
                let mut width = 2usize;
                for seg in segments.iter().rev() {
                    let seg_w = TextMeasure(seg).display_width();
                    let extra = if kept.is_empty() { seg_w } else { seg_w + 1 };
                    if width + extra <= max_width {
                        kept.push(seg);
                        width += extra;
                    } else {
                        break;
                    }
                }
                if !kept.is_empty() {
                    kept.reverse();
                    return format!("…/{}", kept.join("/"));
                }
            }
            self.truncate_start_ellipsis(max_width)
        } else {
            TextMeasure(self.0).truncate_ellipsis(max_width)
        }
    }

    fn truncate_start_ellipsis(self, max_width: usize) -> String {
        if max_width <= 1 {
            return if max_width == 1 {
                "…".to_owned()
            } else {
                String::new()
            };
        }
        let mut plain = String::with_capacity(self.0.len());
        let mut chars = self.0.chars().peekable();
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
            plain.push(ch);
        }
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
}
