use std::path::Path;

use vmux_tui_dom::Theme;

use super::TerminalMode;
use crate::driver::tui::Terminal;

impl TerminalMode {
    pub(crate) fn wrap_text(text: &str, max_width: usize) -> Vec<String> {
        let limit = max_width.max(1);
        let mut lines = Vec::new();
        for paragraph in text.lines() {
            let mut current = String::new();
            let mut current_w = 0usize;
            for word in paragraph.split_whitespace() {
                let word_w = Theme::display_width(word);
                if word_w > limit {
                    if !current.is_empty() {
                        lines.push(std::mem::take(&mut current));
                    }
                    let mut chunk = String::new();
                    let mut chunk_w = 0usize;
                    for ch in word.chars() {
                        let cw = Theme::char_width(ch).max(1);
                        if chunk_w + cw > limit && !chunk.is_empty() {
                            lines.push(std::mem::take(&mut chunk));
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

    pub(crate) fn compact_path(path: &Path, max_width: usize) -> String {
        let shortened = Terminal::home_dir()
            .and_then(|home| {
                let rel = path.strip_prefix(&home).ok()?;
                if rel.as_os_str().is_empty() {
                    Some("~".to_owned())
                } else {
                    Some(format!("~/{}", rel.display()))
                }
            })
            .unwrap_or_else(|| path.display().to_string());
        Theme::fit_title(&shortened, max_width)
    }
}
