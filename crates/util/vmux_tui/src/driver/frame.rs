use std::fmt::Write as _;

use crate::framework::{TuiFrame, TuiRect};
use crate::theme::Theme;

impl TuiFrame {
    pub fn draw_bar(&mut self, rect: TuiRect, left: &str, right: &str, theme: Theme) {
        if rect.w == 0 || rect.h == 0 {
            return;
        }
        let width = usize::from(rect.w);
        let right_w = Theme::display_width(right);
        let left_budget = width.saturating_sub(right_w + 1);
        let left_fit = Theme::truncate_ellipsis(left, left_budget);
        let gap = width.saturating_sub(Theme::display_width(&left_fit) + right_w);
        let row = theme.header_row(&format!("{left_fit}{}{right}", " ".repeat(gap)), width);
        self.put(rect.x, rect.y, &row);
    }

    pub fn draw_box(
        &mut self,
        rect: TuiRect,
        title: &str,
        badge: &str,
        focused: bool,
        lines: &[String],
        theme: Theme,
    ) {
        if rect.w < 4 || rect.h < 3 {
            return;
        }
        let p = theme.palette();
        let border = if focused {
            p.primary
        } else {
            p.bg.lift(p.fg, 24)
        };
        let inner_w = usize::from(rect.w.saturating_sub(2));
        let inner_h = rect.h.saturating_sub(2);
        let header_plain = if badge.is_empty() {
            format!(" {title} ")
        } else {
            format!(" {badge} {title} ")
        };
        let header_fit = Theme::truncate_ellipsis(&header_plain, inner_w.saturating_sub(2));
        let header_styled = if focused {
            theme.fg_bg_bold(p.fg, p.bg, &header_fit)
        } else {
            theme.fg_bg(p.muted, p.bg, &header_fit)
        };
        let fill = inner_w.saturating_sub(1 + Theme::display_width(&header_fit));
        let top = format!(
            "{}{header_styled}{}",
            theme.fg_bg(border, p.bg, "╭─"),
            theme.fg_bg(border, p.bg, &format!("{}╮", "─".repeat(fill)))
        );
        self.put(rect.x, rect.y, &top);
        let right_x = rect.x + rect.w.saturating_sub(1);
        let side = theme.fg_bg(border, p.bg, "│");
        for row_idx in 0..inner_h {
            let y = rect.y + 1 + row_idx;
            let raw = lines
                .get(usize::from(row_idx))
                .map(String::as_str)
                .unwrap_or("");
            let trimmed = Theme::truncate_ellipsis(raw, inner_w.saturating_sub(2));
            let content = if focused {
                theme.fg_bg(p.fg, p.bg, &format!(" {trimmed}"))
            } else {
                theme.fg_bg(p.muted, p.bg, &format!(" {trimmed}"))
            };
            let pad = inner_w.saturating_sub(Theme::display_width(&trimmed) + 1);
            let filler = theme.fg_bg(p.fg, p.bg, &" ".repeat(pad));
            let _ = write!(
                self.content,
                "\x1b[{y};{}H{side}{content}{filler}\x1b[{y};{right_x}H{side}",
                rect.x
            );
        }
        let bottom_y = rect.y + rect.h.saturating_sub(1);
        let bottom = theme.fg_bg(border, p.bg, &format!("╰{}╯", "─".repeat(inner_w)));
        self.put(rect.x, bottom_y, &bottom);
    }

    pub fn draw_plain_snapshot(&self, cols: u16, rows: u16) -> String {
        let w = usize::from(cols.max(1));
        let h = usize::from(rows.max(1));
        let mut grid = vec![vec![' '; w]; h];
        let mut row = 0usize;
        let mut col = 0usize;
        let mut chars = self.content.chars().peekable();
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
                            row = r.saturating_sub(1);
                            col = c.saturating_sub(1);
                        }
                        break;
                    }
                    seq.push(esc);
                }
                continue;
            }
            let width = Theme::char_width(ch);
            if width == 0 {
                continue;
            }
            if row < h && col < w {
                grid[row][col] = ch;
            }
            col = col.saturating_add(width);
        }
        let mut out = String::new();
        for (idx, line) in grid.into_iter().enumerate() {
            if idx > 0 {
                out.push('\n');
            }
            let text: String = line.into_iter().collect();
            out.push_str(text.trim_end());
        }
        out
    }
}
