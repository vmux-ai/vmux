use std::env;

use crate::theme::{Rgb, Theme, ThemePreset};

impl Theme {
    pub fn fg(self, rgb: Rgb, text: &str) -> String {
        if self.color {
            format!("\x1b[38;2;{};{};{}m{text}\x1b[0m", rgb.0, rgb.1, rgb.2)
        } else {
            text.to_owned()
        }
    }

    pub fn fg_bold(self, rgb: Rgb, text: &str) -> String {
        if self.color {
            format!("\x1b[1;38;2;{};{};{}m{text}\x1b[0m", rgb.0, rgb.1, rgb.2)
        } else {
            text.to_owned()
        }
    }

    pub fn bold(self, text: &str) -> String {
        self.fg_bold(self.palette().fg, text)
    }

    pub fn text(self, text: &str) -> String {
        self.fg(self.palette().fg, text)
    }

    pub fn muted(self, text: &str) -> String {
        self.fg(self.palette().muted, text)
    }

    pub fn primary(self, text: &str) -> String {
        self.fg(self.palette().primary, text)
    }

    pub fn accent(self, text: &str) -> String {
        self.fg(self.palette().accent, text)
    }

    pub fn gold(self, text: &str) -> String {
        self.fg(self.palette().gold, text)
    }

    pub fn green(self, text: &str) -> String {
        self.fg(self.palette().green, text)
    }

    pub fn red(self, text: &str) -> String {
        self.fg(self.palette().red, text)
    }

    pub fn fg_bg_bold(self, fg: Rgb, bg: Rgb, text: &str) -> String {
        if self.color {
            format!(
                "\x1b[1;38;2;{};{};{};48;2;{};{};{}m{text}\x1b[0m",
                fg.0, fg.1, fg.2, bg.0, bg.1, bg.2
            )
        } else {
            text.to_owned()
        }
    }

    pub fn fg_bg(self, fg: Rgb, bg: Rgb, text: &str) -> String {
        if self.color {
            format!(
                "\x1b[38;2;{};{};{};48;2;{};{};{}m{text}\x1b[0m",
                fg.0, fg.1, fg.2, bg.0, bg.1, bg.2
            )
        } else {
            text.to_owned()
        }
    }

    pub fn surface_row(self, text: &str, width: usize) -> String {
        self.bg_row(self.palette().surface, text, width)
    }

    pub fn header_row(self, text: &str, width: usize) -> String {
        self.bg_row(self.palette().header, text, width)
    }

    pub fn panel_row(self, text: &str, width: usize) -> String {
        self.bg_row(self.palette().header, text, width)
    }

    fn bg_row(self, color: Rgb, text: &str, width: usize) -> String {
        let trimmed = Self::truncate_ellipsis(text, width);
        let pad = width.saturating_sub(Self::display_width(&trimmed));
        if self.color {
            let bg = format!("\x1b[48;2;{};{};{}m", color.0, color.1, color.2);
            let body = trimmed.replace("\x1b[0m", &format!("\x1b[0m{bg}"));
            format!("{bg}{body}{}\x1b[0m", " ".repeat(pad))
        } else {
            format!("{trimmed}{}", " ".repeat(pad))
        }
    }

    pub fn swatches(self, preset: ThemePreset) -> String {
        let p = preset.palette();
        [p.primary, p.accent, p.green]
            .into_iter()
            .map(|rgb| self.fg(rgb, "●"))
            .collect::<Vec<_>>()
            .join("")
    }

    pub fn theme_list(self, active: ThemePreset) -> String {
        let mut out = String::new();
        for preset in ThemePreset::ALL {
            let marker = if preset == active {
                self.green("★")
            } else {
                " ".into()
            };
            let swatches = self.swatches(preset);
            let name = if preset == active {
                self.bold(preset.id())
            } else {
                preset.id().to_owned()
            };
            out.push_str(&format!("  {marker} {swatches}  {name}\n"));
        }
        out
    }

    pub fn display_width(text: &str) -> usize {
        let mut width = 0usize;
        let mut chars = text.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch == '\x1b' && chars.peek() == Some(&'[') {
                chars.next();
                for esc in chars.by_ref() {
                    if esc.is_ascii_alphabetic() {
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

    pub fn shorten_path(text: &str) -> String {
        if let Some(home) = env::var_os("HOME")
            && let Some(home) = home.to_str()
            && !home.is_empty()
            && home != "/"
        {
            let trimmed = home.trim_end_matches('/');
            if text == trimmed {
                return "~".to_owned();
            }
            if let Some(rest) = text.strip_prefix(trimmed)
                && rest.starts_with('/')
            {
                return format!("~{rest}");
            }
        }
        text.to_owned()
    }

    pub fn fit_title(text: &str, max_width: usize) -> String {
        if max_width == 0 {
            return String::new();
        }
        let shortened = Self::shorten_path(text);
        if Self::display_width(&shortened) <= max_width {
            return shortened;
        }
        if shortened.contains('/') {
            let segments: Vec<&str> = shortened.split('/').filter(|seg| !seg.is_empty()).collect();
            if !segments.is_empty() {
                let mut kept: Vec<&str> = Vec::new();
                let mut width = 2usize;
                for seg in segments.iter().rev() {
                    let seg_w = Self::display_width(seg);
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
            Self::truncate_start_ellipsis(&shortened, max_width)
        } else {
            Self::truncate_ellipsis(&shortened, max_width)
        }
    }

    pub fn short_title(raw: &str, max_width: usize) -> String {
        let mut s = raw.trim();
        if s.ends_with(')') && !s.contains('(') {
            s = s.trim_end_matches(')').trim();
        }
        if let Some((_, rhs)) = s.split_once(':')
            && !s.contains("://")
            && (rhs.starts_with('/') || rhs.starts_with('~'))
        {
            s = rhs.trim();
        }
        let candidate = if !s.contains("://") && s.contains('/') {
            let trimmed = s.trim_end_matches('/');
            if trimmed == "~" {
                "~"
            } else {
                trimmed
                    .rsplit('/')
                    .find(|seg| !seg.is_empty())
                    .unwrap_or(trimmed)
            }
        } else {
            s
        };
        let label = if candidate.is_empty() { s } else { candidate };
        Self::truncate_ellipsis(label, max_width)
    }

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

    fn strip_ansi(text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut chars = text.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch == '\x1b' && chars.peek() == Some(&'[') {
                chars.next();
                for esc in chars.by_ref() {
                    if esc.is_ascii_alphabetic() {
                        break;
                    }
                }
                continue;
            }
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
                continue;
            }
            if in_ansi {
                out.push(ch);
                if ch.is_ascii_alphabetic() {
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
