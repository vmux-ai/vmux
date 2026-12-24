use std::fmt::Write as _;

use bevy_ecs::prelude::{Entity, Query};
use bevy_ecs::system::SystemParam;

use crate::framework::{TuiFrame, TuiRect, TuiScreen};
use crate::theme::Theme;

#[derive(SystemParam)]
pub struct TuiFrameMut<'w, 's> {
    frames: Query<'w, 's, &'static mut TuiFrame>,
    screens: Query<'w, 's, &'static TuiScreen>,
}

impl TuiFrameMut<'_, '_> {
    pub fn screen(&self, entity: Entity) -> Option<&TuiScreen> {
        self.screens.get(entity).ok()
    }

    pub fn begin(&mut self, entity: Entity) {
        if let Ok(mut frame) = self.frames.get_mut(entity) {
            frame.content.clear();
            frame.content.push_str("\x1b[?25l\x1b[0m");
            frame.dirty = false;
        }
    }

    pub fn finish(&mut self, entity: Entity) {
        if let Ok(mut frame) = self.frames.get_mut(entity) {
            frame.dirty = true;
        }
    }

    pub fn put(&mut self, entity: Entity, col: u16, row: u16, text: &str) {
        if let Ok(mut frame) = self.frames.get_mut(entity) {
            let _ = write!(frame.content, "\x1b[{row};{col}H{text}");
        }
    }

    pub fn draw_bar(
        &mut self,
        entity: Entity,
        rect: TuiRect,
        left: &str,
        right: &str,
        theme: Theme,
    ) {
        if rect.w == 0 || rect.h == 0 {
            return;
        }
        let width = usize::from(rect.w);
        let right_w = Theme::display_width(right);
        let left_fit = Theme::truncate_ellipsis(left, width.saturating_sub(right_w + 1));
        let gap = width.saturating_sub(Theme::display_width(&left_fit) + right_w);
        let row = theme.header_row(&format!("{left_fit}{}{right}", " ".repeat(gap)), width);
        self.put(entity, rect.x, rect.y, &row);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_box(
        &mut self,
        entity: Entity,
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
        let Ok(mut frame) = self.frames.get_mut(entity) else {
            return;
        };
        let (p, x, y) = (theme.palette(), rect.x, rect.y);
        let border = if focused {
            p.primary
        } else {
            p.bg.lift(p.fg, 24)
        };
        let text_fg = if focused { p.fg } else { p.muted };
        let inner_w = usize::from(rect.w.saturating_sub(2));
        let (sep, b) = if badge.is_empty() {
            ("", "")
        } else {
            (" ", badge)
        };
        let header_fit =
            Theme::truncate_ellipsis(&format!(" {b}{sep}{title} "), inner_w.saturating_sub(2));
        let header_styled = if focused {
            theme.fg_bg_bold(p.fg, p.bg, &header_fit)
        } else {
            theme.fg_bg(p.muted, p.bg, &header_fit)
        };
        let fill = inner_w.saturating_sub(1 + Theme::display_width(&header_fit));
        let lcap = theme.fg_bg(border, p.bg, "╭─");
        let rcap = theme.fg_bg(border, p.bg, &format!("{}╮", "─".repeat(fill)));
        let _ = write!(frame.content, "\x1b[{y};{x}H{lcap}{header_styled}{rcap}");
        let right_x = x + rect.w.saturating_sub(1);
        let side = theme.fg_bg(border, p.bg, "│");
        for row_idx in 0..rect.h.saturating_sub(2) {
            let row_y = y + 1 + row_idx;
            let raw = lines.get(usize::from(row_idx)).map_or("", String::as_str);
            let trimmed = Theme::truncate_ellipsis(raw, inner_w.saturating_sub(2));
            let content = theme.fg_bg(text_fg, p.bg, &format!(" {trimmed}"));
            let pad = inner_w.saturating_sub(Theme::display_width(&trimmed) + 1);
            let filler = theme.fg_bg(p.fg, p.bg, &" ".repeat(pad));
            let _ = write!(
                frame.content,
                "\x1b[{row_y};{x}H{side}{content}{filler}\x1b[{row_y};{right_x}H{side}"
            );
        }
        let bottom = theme.fg_bg(border, p.bg, &format!("╰{}╯", "─".repeat(inner_w)));
        let bot_y = y + rect.h.saturating_sub(1);
        let _ = write!(frame.content, "\x1b[{bot_y};{x}H{bottom}");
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
            let width = Theme::char_width(ch);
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
