use std::collections::BTreeMap;
use std::fmt::Write as _;

use vmux_api::terminal::{
    FLAG_BOLD, FLAG_DIM, FLAG_INVERSE, FLAG_ITALIC, FLAG_STRIKETHROUGH, FLAG_UNDERLINE, TermColor,
    TermLine,
};
use vmux_ecs::event::TerminalViewportState;

use crate::render::RenderedFrame;
use crate::session::PaneDragTarget;
use crate::theme::{Palette, Rgb, Theme};
use crate::world::{Divider, PaneView, Rect, SplitAxis};

impl RenderedFrame {
    pub(crate) fn visible_line(
        viewport: &TerminalViewportState,
        screen_row: u16,
        pane_rows: u16,
        scroll_top: Option<u32>,
    ) -> Option<&TermLine> {
        let base = match scroll_top {
            Some(top) => top,
            None => viewport
                .total_rows
                .saturating_sub(u32::from(pane_rows))
                .max(viewport.first_row),
        };
        let target = base + u32::from(screen_row);
        viewport
            .rows
            .iter()
            .find(|(row, _)| *row == target)
            .map(|(_, line)| line)
    }

    pub(super) fn cursor_coords(
        rect: Rect,
        viewport: &TerminalViewportState,
        pane_gap: bool,
    ) -> Option<(u16, u16)> {
        let cursor = viewport.cursor.as_ref()?;
        if !cursor.visible {
            return None;
        }
        let inset = u16::from(pane_gap);
        let inner_w = rect.w.saturating_sub(inset * 2);
        let inner_h = rect.h.saturating_sub(inset * 2);
        if inner_w == 0 || inner_h == 0 {
            return None;
        }
        let base = viewport
            .total_rows
            .saturating_sub(u32::from(inner_h))
            .max(viewport.first_row);
        let rel_row = cursor.row.saturating_sub(base).min(u32::from(inner_h - 1)) as u16;
        let cx = rect.x + inset + cursor.col.min(inner_w - 1);
        let cy = rect.y + inset + rel_row;
        Some((cy, cx))
    }

    pub(super) fn draw_split_pane(out: &mut String, pane: &PaneView, theme: Theme, dimmed: bool) {
        let p = theme.palette();
        let cols = usize::from(pane.rect.w);
        let paint_bg = theme.color;
        for row_idx in 0..pane.rect.h {
            let y = pane.rect.y + row_idx;
            let content = match pane
                .viewport
                .as_ref()
                .and_then(|vp| Self::visible_line(vp, row_idx, pane.rect.h, pane.scroll_top))
            {
                Some(line) => Self::render_term_line(line, cols, p, theme.color, paint_bg, dimmed),
                None => Self::blank_term_line(cols, p, paint_bg),
            };
            let _ = write!(out, "\x1b[{y};{}H{content}\x1b[0m", pane.rect.x);
        }
    }

    pub(super) fn draw_boxed_pane(out: &mut String, pane: &PaneView, theme: Theme) {
        let p = theme.palette();
        let border = if pane.focused {
            p.primary
        } else {
            p.bg.lift(p.fg, 22)
        };
        let inner_w = usize::from(pane.rect.w.saturating_sub(2));
        let inner_h = pane.rect.h.saturating_sub(2);
        let paint_bg = theme.color;
        let title_plain = format!(
            " {} ",
            Theme::short_title(&pane.title, inner_w.saturating_sub(4))
        );
        let title = Theme::truncate_ellipsis(&title_plain, inner_w.saturating_sub(2));
        let title_styled = if pane.focused {
            theme.fg_bg_bold(p.fg, p.bg, &title)
        } else {
            theme.fg_bg(p.muted, p.bg, &title)
        };
        let fill = inner_w.saturating_sub(1 + Theme::display_width(&title));
        let _ = write!(
            out,
            "\x1b[{};{}H{}{title_styled}{}",
            pane.rect.y,
            pane.rect.x,
            theme.fg_bg(border, p.bg, "╭─"),
            theme.fg_bg(border, p.bg, &format!("{}╮", "─".repeat(fill)))
        );
        for row_idx in 0..inner_h {
            let y = pane.rect.y + 1 + row_idx;
            let content = match pane
                .viewport
                .as_ref()
                .and_then(|vp| Self::visible_line(vp, row_idx, inner_h, pane.scroll_top))
            {
                Some(line) => {
                    Self::render_term_line(line, inner_w, p, theme.color, paint_bg, false)
                }
                None => Self::blank_term_line(inner_w, p, paint_bg),
            };
            let right_x = pane.rect.x + pane.rect.w.saturating_sub(1);
            let _ = write!(
                out,
                "\x1b[{y};{}H{}{content}\x1b[0m\x1b[{y};{right_x}H{}",
                pane.rect.x,
                theme.fg_bg(border, p.bg, "│"),
                theme.fg_bg(border, p.bg, "│")
            );
        }
        let bottom_y = pane.rect.y + pane.rect.h.saturating_sub(1);
        let _ = write!(
            out,
            "\x1b[{bottom_y};{}H{}",
            pane.rect.x,
            theme.fg_bg(border, p.bg, &format!("╰{}╯", "─".repeat(inner_w)))
        );
    }

    pub(crate) fn draw_dividers(
        out: &mut String,
        ws: Rect,
        dividers: &[Divider],
        focused: Option<Rect>,
        dragged_panes: &[PaneDragTarget],
        theme: Theme,
    ) {
        let mut cells: BTreeMap<(u16, u16), (u8, bool, bool)> = BTreeMap::new();
        for div in dividers {
            if !div.visible {
                continue;
            }
            let dragged = dragged_panes.iter().any(|target| {
                target.split == div.split
                    && target.previous == div.previous
                    && target.next == div.next
            });
            match div.axis {
                SplitAxis::Vertical => {
                    for dy in 0..div.len {
                        let x = div.x;
                        let y = div.y + dy;
                        let entry = cells.entry((x, y)).or_insert((0, false, false));
                        entry.0 |= 0b0011;
                        entry.1 |= Self::touches_focused(x, y, focused);
                        entry.2 |= dragged;
                    }
                }
                SplitAxis::Horizontal => {
                    for dx in 0..div.len {
                        let x = div.x + dx;
                        let y = div.y;
                        let entry = cells.entry((x, y)).or_insert((0, false, false));
                        entry.0 |= 0b1100;
                        entry.1 |= Self::touches_focused(x, y, focused);
                        entry.2 |= dragged;
                    }
                }
            }
        }
        let p = theme.palette();
        let muted = p.bg.lift(p.fg, 24);
        for (&(x, y), &(mask, active, dragged)) in &cells {
            let up = y > ws.y
                && cells
                    .get(&(x, y - 1))
                    .is_some_and(|(m, _, _)| m & 0b0011 != 0);
            let down = cells
                .get(&(x, y + 1))
                .is_some_and(|(m, _, _)| m & 0b0011 != 0);
            let left = x > ws.x
                && cells
                    .get(&(x - 1, y))
                    .is_some_and(|(m, _, _)| m & 0b1100 != 0);
            let right = cells
                .get(&(x + 1, y))
                .is_some_and(|(m, _, _)| m & 0b1100 != 0);
            let glyph = if active && !dragged {
                let up_a = up
                    && cells
                        .get(&(x, y - 1))
                        .is_some_and(|(m, a, _)| *a && m & 0b0011 != 0);
                let down_a = down
                    && cells
                        .get(&(x, y + 1))
                        .is_some_and(|(m, a, _)| *a && m & 0b0011 != 0);
                let left_a = left
                    && cells
                        .get(&(x - 1, y))
                        .is_some_and(|(m, a, _)| *a && m & 0b1100 != 0);
                let right_a = right
                    && cells
                        .get(&(x + 1, y))
                        .is_some_and(|(m, a, _)| *a && m & 0b1100 != 0);
                Self::active_divider_glyph(mask, up_a, down_a, left_a, right_a)
            } else {
                Self::divider_glyph(mask, up, down, left, right)
            };
            let color = if dragged {
                p.gold
            } else if active {
                p.primary
            } else {
                muted
            };
            let _ = write!(out, "\x1b[{y};{x}H{}", theme.fg_bg(color, p.bg, glyph));
        }
    }

    fn active_divider_glyph(
        mask: u8,
        up: bool,
        down: bool,
        left: bool,
        right: bool,
    ) -> &'static str {
        match (up, down, left, right) {
            (false, true, false, true) => "┌",
            (true, false, false, true) => "└",
            (false, true, true, false) => "┐",
            (true, false, true, false) => "┘",
            (true, true, false, false)
            | (true, false, false, false)
            | (false, true, false, false) => "│",
            (false, false, true, true)
            | (false, false, true, false)
            | (false, false, false, true) => "─",
            _ => Self::divider_glyph(mask, up, down, left, right),
        }
    }

    fn divider_glyph(mask: u8, up: bool, down: bool, left: bool, right: bool) -> &'static str {
        match (mask, up, down, left, right) {
            (0b1111, true, true, true, true) => "┼",
            (0b1111, false, true, true, true) => "┬",
            (0b1111, true, false, true, true) => "┴",
            (0b1111, true, true, false, true) => "├",
            (0b1111, true, true, true, false) => "┤",
            (0b1111, ..) => "┼",
            (0b0011, _, _, true, true) => "┼",
            (0b0011, _, _, true, false) => "┤",
            (0b0011, _, _, false, true) => "├",
            (0b0011, ..) => "│",
            (0b1100, true, true, _, _) => "┼",
            (0b1100, true, false, _, _) => "┴",
            (0b1100, false, true, _, _) => "┬",
            _ => "─",
        }
    }

    fn touches_focused(x: u16, y: u16, focused: Option<Rect>) -> bool {
        let Some(rect) = focused else {
            return false;
        };
        let adj_x = x + 1 == rect.x || x == rect.x + rect.w;
        let in_y = y >= rect.y && y < rect.y + rect.h;
        let adj_y = y + 1 == rect.y || y == rect.y + rect.h;
        let in_x = x >= rect.x && x < rect.x + rect.w;
        (adj_x && in_y) || (adj_y && in_x) || (adj_x && adj_y)
    }

    fn blank_term_line(cols: usize, palette: Palette, paint_bg: bool) -> String {
        if paint_bg {
            let Rgb(r, g, b) = palette.bg;
            format!("\x1b[48;2;{r};{g};{b}m{}", " ".repeat(cols))
        } else {
            " ".repeat(cols)
        }
    }

    fn render_term_line(
        line: &TermLine,
        max_cols: usize,
        palette: Palette,
        color: bool,
        paint_bg: bool,
        dimmed: bool,
    ) -> String {
        let mut out = String::new();
        let bg_code = if paint_bg {
            let Rgb(r, g, b) = palette.bg;
            format!("\x1b[48;2;{r};{g};{b}m")
        } else {
            String::new()
        };
        if paint_bg {
            out.push_str(&bg_code);
        }
        let mut col = 0usize;
        for span in &line.spans {
            let start = usize::from(span.col);
            if start > col && col < max_cols {
                let gap = start.min(max_cols) - col;
                out.push_str(&" ".repeat(gap));
                col += gap;
            }
            if col >= max_cols {
                break;
            }
            if color {
                Self::write_span_style(
                    &mut out, &span.fg, &span.bg, span.flags, palette, paint_bg, dimmed,
                );
            }
            for ch in span.text.chars() {
                let w = Theme::char_width(ch);
                if col + w > max_cols {
                    break;
                }
                out.push(ch);
                col += w;
            }
            if color {
                out.push_str("\x1b[0m");
                if paint_bg {
                    out.push_str(&bg_code);
                }
            }
        }
        if col < max_cols {
            out.push_str(&" ".repeat(max_cols - col));
        }
        out
    }

    fn write_span_style(
        out: &mut String,
        fg: &TermColor,
        bg: &TermColor,
        flags: u16,
        palette: Palette,
        paint_bg: bool,
        dimmed: bool,
    ) {
        out.push_str("\x1b[0");
        if flags & FLAG_BOLD != 0 {
            out.push_str(";1");
        }
        if flags & FLAG_DIM != 0 {
            out.push_str(";2");
        }
        if flags & FLAG_ITALIC != 0 {
            out.push_str(";3");
        }
        if flags & FLAG_UNDERLINE != 0 {
            out.push_str(";4");
        }
        if flags & FLAG_INVERSE != 0 {
            out.push_str(";7");
        }
        if flags & FLAG_STRIKETHROUGH != 0 {
            out.push_str(";9");
        }
        let resolved_fg =
            Self::resolve_color(fg, palette).or_else(|| paint_bg.then_some(palette.fg));
        if let Some(fg_rgb) = resolved_fg {
            let Rgb(r, g, b) = if dimmed {
                fg_rgb.lerp(palette.bg, 28, 100)
            } else {
                fg_rgb
            };
            let _ = write!(out, ";38;2;{r};{g};{b}");
        }
        let resolved_bg =
            Self::resolve_color(bg, palette).or_else(|| paint_bg.then_some(palette.bg));
        if let Some(Rgb(r, g, b)) = resolved_bg {
            let _ = write!(out, ";48;2;{r};{g};{b}");
        }
        out.push('m');
    }
}
