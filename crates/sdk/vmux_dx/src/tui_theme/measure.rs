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
        if usize::from(*self) <= max_width {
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
            let w = if ch.is_control() {
                0
            } else {
                UnicodeWidthChar::width(ch).unwrap_or(0)
            };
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

impl From<TextMeasure<'_>> for usize {
    fn from(measure: TextMeasure<'_>) -> Self {
        let mut width = 0usize;
        let mut chars = measure.0.chars().peekable();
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
            width += if ch.is_control() {
                0
            } else {
                UnicodeWidthChar::width(ch).unwrap_or(0)
            };
        }
        width
    }
}

#[derive(Clone, Copy)]
pub(crate) struct TextTitle<'a>(pub(crate) &'a str);

impl fmt::Display for TextTitle<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Some(max_width) = f.precision() else {
            return f.write_str(self.0);
        };
        if max_width == 0 {
            return Ok(());
        }
        if usize::from(TextMeasure(self.0)) <= max_width {
            return f.write_str(self.0);
        }
        if !self.0.contains('/') {
            return write!(f, "{:.max_width$}", TextMeasure(self.0));
        }
        let segments: Vec<&str> = self.0.split('/').filter(|seg| !seg.is_empty()).collect();
        if !segments.is_empty() {
            let mut kept: Vec<&str> = Vec::new();
            let mut width = 2usize;
            for seg in segments.iter().rev() {
                let seg_w = usize::from(TextMeasure(seg));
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
                return write!(f, "…/{}", kept.join("/"));
            }
        }
        if max_width <= 1 {
            return f.write_char('…');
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
            let w = if ch.is_control() {
                0
            } else {
                UnicodeWidthChar::width(ch).unwrap_or(0)
            };
            if width + w > limit {
                break;
            }
            kept.push(ch);
            width += w;
        }
        kept.reverse();
        f.write_char('…')?;
        for ch in kept {
            f.write_char(ch)?;
        }
        Ok(())
    }
}
