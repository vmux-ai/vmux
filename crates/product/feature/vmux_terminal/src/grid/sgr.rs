use vte::{Params, ParamsIter};

use super::buffer::DirtyRow;
use super::cell::{CellFlags, TerminalColor, TerminalGrid};
use super::erase::ResetCursorAttrs;

#[derive(Clone, Copy)]
pub(super) struct CsiSgrOp;

impl From<(&mut TerminalGrid, bool, &Params)> for CsiSgrOp {
    fn from((grid, alt_screen, params): (&mut TerminalGrid, bool, &Params)) -> Self {
        let screen = if alt_screen {
            &mut grid.alternate
        } else {
            &mut grid.primary
        };
        if params.is_empty() {
            let _ = ResetCursorAttrs::from(screen);
            return Self;
        }
        let mut iter = params.iter();
        while let Some(sub) = iter.next() {
            let code = sub.first().copied().unwrap_or(0);
            match code {
                0 => {
                    let _ = ResetCursorAttrs::from(&mut *screen);
                }
                1 => screen.cursor.flags |= CellFlags::BOLD,
                2 => screen.cursor.flags |= CellFlags::DIM,
                3 => screen.cursor.flags |= CellFlags::ITALIC,
                4 => {
                    screen.cursor.flags &= !CellFlags::ALL_UNDERLINES;
                    match sub.get(1).copied().unwrap_or(1) {
                        0 => {}
                        1 => screen.cursor.flags |= CellFlags::UNDERLINE,
                        2 => screen.cursor.flags |= CellFlags::DOUBLE_UNDERLINE,
                        3 => screen.cursor.flags |= CellFlags::UNDERCURL,
                        4 => screen.cursor.flags |= CellFlags::DOTTED_UNDERLINE,
                        5 => screen.cursor.flags |= CellFlags::DASHED_UNDERLINE,
                        _ => screen.cursor.flags |= CellFlags::UNDERLINE,
                    }
                }
                7 => screen.cursor.flags |= CellFlags::INVERSE,
                8 => screen.cursor.flags |= CellFlags::HIDDEN,
                9 => screen.cursor.flags |= CellFlags::STRIKEOUT,
                21 => {
                    screen.cursor.flags &= !CellFlags::ALL_UNDERLINES;
                    screen.cursor.flags |= CellFlags::DOUBLE_UNDERLINE;
                }
                22 => screen.cursor.flags &= !(CellFlags::BOLD | CellFlags::DIM),
                23 => screen.cursor.flags &= !CellFlags::ITALIC,
                24 => screen.cursor.flags &= !CellFlags::ALL_UNDERLINES,
                27 => screen.cursor.flags &= !CellFlags::INVERSE,
                28 => screen.cursor.flags &= !CellFlags::HIDDEN,
                29 => screen.cursor.flags &= !CellFlags::STRIKEOUT,
                30..=37 => screen.cursor.fg = TerminalColor::Indexed((code - 30) as u8),
                38 => {
                    let mut color = None;
                    let _ = ExtendedColorParse::from((sub, &mut iter, &mut color));
                    if let Some(parsed) = color {
                        screen.cursor.fg = parsed;
                    }
                }
                39 => screen.cursor.fg = TerminalColor::Default,
                40..=47 => screen.cursor.bg = TerminalColor::Indexed((code - 40) as u8),
                48 => {
                    let mut color = None;
                    let _ = ExtendedColorParse::from((sub, &mut iter, &mut color));
                    if let Some(parsed) = color {
                        screen.cursor.bg = parsed;
                    }
                }
                49 => screen.cursor.bg = TerminalColor::Default,
                58 => {
                    let mut color = None;
                    let _ = ExtendedColorParse::from((sub, &mut iter, &mut color));
                    if let Some(parsed) = color {
                        screen.cursor.underline_color = Some(parsed);
                    }
                }
                59 => screen.cursor.underline_color = None,
                90..=97 => screen.cursor.fg = TerminalColor::Indexed((code - 90 + 8) as u8),
                100..=107 => screen.cursor.bg = TerminalColor::Indexed((code - 100 + 8) as u8),
                _ => {}
            }
        }
        let row = screen.cursor.row;
        let _ = DirtyRow::from((grid, row));
        Self
    }
}

#[derive(Clone, Copy)]
struct ExtendedColorParse;

impl<'a> From<(&[u16], &mut ParamsIter<'a>, &mut Option<TerminalColor>)> for ExtendedColorParse {
    fn from((sub, iter, out): (&[u16], &mut ParamsIter<'a>, &mut Option<TerminalColor>)) -> Self {
        if sub.len() >= 2 {
            match sub[1] {
                5 if sub.len() >= 3 => {
                    *out = Some(TerminalColor::Indexed((sub[2] & 0xFF) as u8));
                }
                2 if sub.len() >= 6 => {
                    *out = Some(TerminalColor::Rgb(
                        (sub[3] & 0xFF) as u8,
                        (sub[4] & 0xFF) as u8,
                        (sub[5] & 0xFF) as u8,
                    ));
                }
                2 if sub.len() >= 5 => {
                    *out = Some(TerminalColor::Rgb(
                        (sub[2] & 0xFF) as u8,
                        (sub[3] & 0xFF) as u8,
                        (sub[4] & 0xFF) as u8,
                    ));
                }
                _ => {}
            }
            return Self;
        }
        let Some(kind) = iter.next().and_then(|s| s.first().copied()) else {
            return Self;
        };
        match kind {
            5 => {
                if let Some(idx) = iter.next().and_then(|s| s.first().copied()) {
                    *out = Some(TerminalColor::Indexed((idx & 0xFF) as u8));
                }
            }
            2 => {
                let r = iter.next().and_then(|s| s.first().copied());
                let g = iter.next().and_then(|s| s.first().copied());
                let b = iter.next().and_then(|s| s.first().copied());
                if let (Some(r), Some(g), Some(b)) = (r, g, b) {
                    *out = Some(TerminalColor::Rgb(
                        (r & 0xFF) as u8,
                        (g & 0xFF) as u8,
                        (b & 0xFF) as u8,
                    ));
                }
            }
            _ => {}
        }
        Self
    }
}
