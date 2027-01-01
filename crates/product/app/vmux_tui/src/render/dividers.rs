use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::session::PaneDragTarget;
use crate::theme::{AnsiFgBg, Rgb, Theme};
use crate::world::{Divider, Rect, SplitAxis};

#[derive(Clone, Copy)]
struct DividerFocusTouch(u16, u16, Option<Rect>);

impl From<DividerFocusTouch> for bool {
    fn from(DividerFocusTouch(x, y, focused): DividerFocusTouch) -> Self {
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

#[derive(Clone, Copy)]
struct DividerGlyph(u8, bool, bool, bool, bool, bool);

impl From<DividerGlyph> for &'static str {
    fn from(DividerGlyph(mask, up, down, left, right, active): DividerGlyph) -> Self {
        if active {
            match (up, down, left, right) {
                (false, true, false, true) => return "┌",
                (true, false, false, true) => return "└",
                (false, true, true, false) => return "┐",
                (true, false, true, false) => return "┘",
                (true, true, false, false)
                | (true, false, false, false)
                | (false, true, false, false) => return "│",
                (false, false, true, true)
                | (false, false, true, false)
                | (false, false, false, true) => return "─",
                _ => {}
            }
        }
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
}

pub(crate) struct DividersCanvas<'a>(
    pub(crate) Rect,
    pub(crate) &'a [Divider],
    pub(crate) Option<Rect>,
    pub(crate) &'a [PaneDragTarget],
    pub(crate) Theme,
);

impl From<DividersCanvas<'_>> for String {
    fn from(
        DividersCanvas(ws, dividers, focused, dragged_panes, theme): DividersCanvas<'_>,
    ) -> Self {
        let mut out = Self::new();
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
                        entry.1 |= bool::from(DividerFocusTouch(x, y, focused));
                        entry.2 |= dragged;
                    }
                }
                SplitAxis::Horizontal => {
                    for dx in 0..div.len {
                        let (x, y) = (div.x + dx, div.y);
                        let entry = cells.entry((x, y)).or_insert((0, false, false));
                        entry.0 |= 0b1100;
                        entry.1 |= bool::from(DividerFocusTouch(x, y, focused));
                        entry.2 |= dragged;
                    }
                }
            }
        }
        let p = theme.palette;
        let muted = Rgb::from((p.bg, p.fg, 24, 100));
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
                <&str>::from(DividerGlyph(mask, up_a, down_a, left_a, right_a, true))
            } else {
                <&str>::from(DividerGlyph(mask, up, down, left, right, false))
            };
            let color = if dragged {
                p.gold
            } else if active {
                p.primary
            } else {
                muted
            };
            let _ = write!(
                out,
                "\x1b[{y};{x}H{}",
                String::from(AnsiFgBg(theme, color, p.bg, glyph))
            );
        }
        out
    }
}
