use std::mem;
use std::path::Path;

use crate::tui_theme::{TextMeasure, TextTitle};

pub(crate) struct TextWrap<'a>(pub(crate) &'a str);

impl TextWrap<'_> {
    pub(crate) fn lines(self, max_width: usize) -> Vec<String> {
        let limit = max_width.max(1);
        let mut lines = Vec::new();
        for paragraph in self.0.lines() {
            let mut current = String::new();
            let mut current_w = 0usize;
            for word in paragraph.split_whitespace() {
                let word_w = TextMeasure(word).display_width();
                if word_w > limit {
                    if !current.is_empty() {
                        lines.push(mem::take(&mut current));
                    }
                    let mut chunk = String::new();
                    let mut chunk_w = 0usize;
                    for ch in word.chars() {
                        let cw = TextTitle::char_width(ch).max(1);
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

impl CompactPath<'_> {
    pub(crate) fn fit(self, max_width: usize) -> String {
        let shortened = vmux_path::UserHome::current()
            .and_then(|home| {
                let rel = self.0.strip_prefix(home.as_path()).ok()?;
                if rel.as_os_str().is_empty() {
                    Some("~".to_owned())
                } else {
                    Some(format!("~/{}", rel.display()))
                }
            })
            .unwrap_or_else(|| self.0.display().to_string());
        TextTitle(&shortened).fit_title(max_width)
    }
}
