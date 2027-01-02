use std::fmt;
use std::mem;
use std::path::Path;

use unicode_width::UnicodeWidthChar;

use crate::tui_theme::{TextMeasure, TextTitle};

pub(crate) struct TextWrap<'a>(pub(crate) &'a str, pub(crate) usize);

impl From<TextWrap<'_>> for Vec<String> {
    fn from(wrap: TextWrap<'_>) -> Self {
        let limit = wrap.1.max(1);
        let mut lines = Self::new();
        for paragraph in wrap.0.lines() {
            let mut current = String::new();
            let mut current_w = 0usize;
            for word in paragraph.split_whitespace() {
                let word_w = usize::from(TextMeasure(word));
                if word_w > limit {
                    if !current.is_empty() {
                        lines.push(mem::take(&mut current));
                    }
                    let mut chunk = String::new();
                    let mut chunk_w = 0usize;
                    for ch in word.chars() {
                        let cw = if ch.is_control() {
                            1
                        } else {
                            UnicodeWidthChar::width(ch).unwrap_or(0).max(1)
                        };
                        if chunk_w + cw > limit && !chunk.is_empty() {
                            lines.push(mem::take(&mut chunk));
                            chunk_w = 0;
                        }
                        chunk.push(ch);
                        chunk_w += cw;
                    }
                    current = chunk;
                    current_w = chunk_w;
                } else if current.is_empty() {
                    current.push_str(word);
                    current_w = word_w;
                } else if current_w + 1 + word_w <= limit {
                    current.push(' ');
                    current.push_str(word);
                    current_w += 1 + word_w;
                } else {
                    lines.push(current);
                    current = word.to_owned();
                    current_w = word_w;
                }
            }
            if !current.is_empty() || lines.is_empty() {
                lines.push(current);
            }
        }
        lines
    }
}

pub(crate) struct CompactPath<'a>(pub(crate) &'a Path);

impl fmt::Display for CompactPath<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let shortened = vmux_path::UserHome::try_from(())
            .ok()
            .and_then(|home| {
                let rel = self.0.strip_prefix(&home.0).ok()?;
                if rel.as_os_str().is_empty() {
                    Some("~".to_owned())
                } else {
                    Some(format!("~/{}", rel.display()))
                }
            })
            .unwrap_or_else(|| self.0.display().to_string());
        if let Some(max_width) = f.precision() {
            write!(f, "{:.max_width$}", TextTitle(&shortened))
        } else {
            f.write_str(&shortened)
        }
    }
}
