use std::fmt::{self, Write};

use unicode_width::UnicodeWidthChar;

#[derive(Clone, Copy)]
pub(crate) struct TextMeasure<'a>(pub(crate) &'a str);

impl fmt::Display for TextMeasure<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Some(max_width) = f.precision() else {
            return f.write_str(self.0);
        };
        if max_width == 0 {
            return Ok(());
        }
        if self.display_width() <= max_width {
            return f.write_str(self.0);
        }
        let limit = max_width.saturating_sub(1);
        let mut width = 0usize;
        let mut in_ansi = false;
        let mut saw_ansi = false;
        let mut chars = self.0.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch == '\x1b' && chars.peek() == Some(&'[') {
                in_ansi = true;
                saw_ansi = true;
                f.write_char(ch)?;
                if let Some(bracket) = chars.next() {
                    f.write_char(bracket)?;
                }
                continue;
            }
            if in_ansi {
                f.write_char(ch)?;
                if ('\x40'..='\x7e').contains(&ch) {
                    in_ansi = false;
                }
                continue;
            }
            let w = TextTitle::char_width(ch);
            if width + w > limit {
                f.write_char('…')?;
                if saw_ansi {
                    f.write_str("\x1b[0m")?;
                }
                break;
            }
            f.write_char(ch)?;
            width += w;
        }
        Ok(())
    }
}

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
}

#[derive(Clone, Copy)]
pub(crate) struct TextTitle<'a>(pub(crate) &'a str);

impl TextTitle<'_> {
    pub(crate) fn char_width(ch: char) -> usize {
        if ch.is_control() {
            return 0;
        }
        UnicodeWidthChar::width(ch).unwrap_or(0)
    }

    pub(crate) fn fit_title(self, max_width: usize) -> String {
        if max_width == 0 {
            return String::new();
        }
        if TextMeasure(self.0).display_width() <= max_width {
            return self.0.to_owned();
        }
        if !self.0.contains('/') {
            return format!("{:.max_width$}", TextMeasure(self.0));
        }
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
        if max_width <= 1 {
            return "…".to_owned();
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
