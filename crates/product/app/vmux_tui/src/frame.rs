use std::fmt;

use crate::framework::{TuiFrame, TuiRect};
use crate::theme::{AnsiFgBg, AnsiFgBgBold, DisplayWidth, HeaderRow, Rgb, Theme, TruncatedText};

pub struct TuiBarDraw<'a> {
    pub rect: TuiRect,
    pub left: &'a str,
    pub right: &'a str,
    pub theme: Theme,
}

impl fmt::Display for TuiBarDraw<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.rect.w == 0 || self.rect.h == 0 {
            return Ok(());
        }
        let width = usize::from(self.rect.w);
        let right_w = DisplayWidth::from(self.right).0;
        let left_fit = String::from(TruncatedText(self.left, width.saturating_sub(right_w + 1)));
        let gap = width.saturating_sub(DisplayWidth::from(&left_fit).0 + right_w);
        let row = String::from(HeaderRow(
            self.theme,
            &format!("{left_fit}{}{}", " ".repeat(gap), self.right),
            width,
        ));
        write!(f, "\x1b[{};{}H{row}", self.rect.y, self.rect.x)
    }
}

pub struct TuiBoxDraw<'a> {
    pub rect: TuiRect,
    pub title: &'a str,
    pub badge: &'a str,
    pub focused: bool,
    pub lines: &'a [String],
    pub theme: Theme,
}

impl fmt::Display for TuiBoxDraw<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.rect.w < 4 || self.rect.h < 3 {
            return Ok(());
        }
        let (p, x, y) = (self.theme.palette, self.rect.x, self.rect.y);
        let border = if self.focused {
            p.primary
        } else {
            Rgb::from((p.bg, p.fg, 24, 100))
        };
        let text_fg = if self.focused { p.fg } else { p.muted };
        let inner_w = usize::from(self.rect.w.saturating_sub(2));
        let (sep, b) = if self.badge.is_empty() {
            ("", "")
        } else {
            (" ", self.badge)
        };
        let header_fit = String::from(TruncatedText(
            &format!(" {b}{sep}{} ", self.title),
            inner_w.saturating_sub(2),
        ));
        let header_styled = if self.focused {
            String::from(AnsiFgBgBold(self.theme, p.fg, p.bg, &header_fit))
        } else {
            String::from(AnsiFgBg(self.theme, p.muted, p.bg, &header_fit))
        };
        let fill = inner_w.saturating_sub(1 + DisplayWidth::from(&header_fit).0);
        let lcap = String::from(AnsiFgBg(self.theme, border, p.bg, "╭─"));
        let rcap = String::from(AnsiFgBg(
            self.theme,
            border,
            p.bg,
            &format!("{}╮", "─".repeat(fill)),
        ));
        write!(f, "\x1b[{y};{x}H{lcap}{header_styled}{rcap}")?;
        let right_x = x + self.rect.w.saturating_sub(1);
        let side = String::from(AnsiFgBg(self.theme, border, p.bg, "│"));
        for row_idx in 0..self.rect.h.saturating_sub(2) {
            let row_y = y + 1 + row_idx;
            let raw = self
                .lines
                .get(usize::from(row_idx))
                .map_or("", String::as_str);
            let trimmed = String::from(TruncatedText(raw, inner_w.saturating_sub(2)));
            let content = String::from(AnsiFgBg(self.theme, text_fg, p.bg, &format!(" {trimmed}")));
            let pad = inner_w.saturating_sub(DisplayWidth::from(&trimmed).0 + 1);
            let filler = String::from(AnsiFgBg(self.theme, p.fg, p.bg, &" ".repeat(pad)));
            write!(
                f,
                "\x1b[{row_y};{x}H{side}{content}{filler}\x1b[{row_y};{right_x}H{side}"
            )?;
        }
        let bottom = String::from(AnsiFgBg(
            self.theme,
            border,
            p.bg,
            &format!("╰{}╯", "─".repeat(inner_w)),
        ));
        let bot_y = y + self.rect.h.saturating_sub(1);
        write!(f, "\x1b[{bot_y};{x}H{bottom}")
    }
}

pub struct TuiFrameSnapshot<'a> {
    pub frame: &'a TuiFrame,
    pub cols: u16,
    pub rows: u16,
}

impl From<TuiFrameSnapshot<'_>> for String {
    fn from(snapshot: TuiFrameSnapshot<'_>) -> Self {
        let (w, h) = (
            usize::from(snapshot.cols.max(1)),
            usize::from(snapshot.rows.max(1)),
        );
        let mut grid = vec![vec![' '; w]; h];
        let (mut row, mut col) = (0usize, 0usize);
        let mut chars = snapshot.frame.content.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch == '\x1b' && chars.peek() == Some(&'[') {
                chars.next();
                let mut seq = String::new();
                for esc in chars.by_ref() {
                    if esc.is_ascii_alphabetic() {
                        if esc == 'H' {
                            let mut parts = seq.split(';');
                            let r = parts
                                .next()
                                .and_then(|s| s.parse::<usize>().ok())
                                .unwrap_or(1);
                            let c = parts
                                .next()
                                .and_then(|s| s.parse::<usize>().ok())
                                .unwrap_or(1);
                            (row, col) = (r.saturating_sub(1), c.saturating_sub(1));
                        }
                        break;
                    }
                    seq.push(esc);
                }
                continue;
            }
            let width = DisplayWidth::from(ch).0;
            if width > 0 {
                if row < h && col < w {
                    grid[row][col] = ch;
                }
                col = col.saturating_add(width);
            }
        }
        let mut lines = Vec::with_capacity(h);
        for line in grid {
            let text: String = line.into_iter().collect();
            lines.push(text.trim_end().to_owned());
        }
        lines.join("\n")
    }
}
