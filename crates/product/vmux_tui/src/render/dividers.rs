use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::session::PaneDragTarget;
use crate::theme::Theme;
use crate::world::{Divider, Rect, SplitAxis};

pub(crate) struct DividersCanvas<'a> {
    pub(crate) out: &'a mut String,
    pub(crate) theme: Theme,
}

impl DividersCanvas<'_> {
    pub(crate) fn draw(
        self,
        ws: Rect,
        dividers: &[Divider],
        focused: Option<Rect>,
        dragged_panes: &[PaneDragTarget],
    ) {
        let theme = self.theme;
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
                        let (x, y) = (div.x, div.y + dy);
                        let entry = cells.entry((x, y)).or_insert((0, false, false));
                        entry.0 |= 0b0011;
                        entry.1 |= Divider::touches_focused(x, y, focused);
                        entry.2 |= dragged;
                    }
                }
                SplitAxis::Horizontal => {
                    for dx in 0..div.len {
                        let (x, y) = (div.x + dx, div.y);
                        let entry = cells.entry((x, y)).or_insert((0, false, false));
                        entry.0 |= 0b1100;
                        entry.1 |= Divider::touches_focused(x, y, focused);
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
                Divider::active_glyph(mask, up_a, down_a, left_a, right_a)
            } else {
                Divider::glyph(mask, up, down, left, right)
            };
            let color = if dragged {
                p.gold
            } else if active {
                p.primary
            } else {
                muted
            };
            let _ = write!(self.out, "\x1b[{y};{x}H{}", theme.fg_bg(color, p.bg, glyph));
        }
    }
}

impl Divider {
    fn active_glyph(mask: u8, up: bool, down: bool, left: bool, right: bool) -> &'static str {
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
            _ => Self::glyph(mask, up, down, left, right),
        }
    }

    fn glyph(mask: u8, up: bool, down: bool, left: bool, right: bool) -> &'static str {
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
}
