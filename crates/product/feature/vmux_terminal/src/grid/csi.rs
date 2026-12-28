use vmux_ecs::time::Instant;
use vte::Params;

use super::buffer::{ScrollDown, ScrollUp};
use super::cell::{TerminalGrid, TerminalModes};
use super::erase::{ClearLine, ClearScreen, DeleteChars, EraseChars, InsertChars, SwapAltScreen};
use super::keyboard::KITTY_KEYBOARD_MAX_STACK_DEPTH;
use super::performer::GotoPos;

#[derive(Clone, Copy)]
pub(super) struct CsiCursorOp;

impl From<(&mut TerminalGrid, &TerminalModes, &Params, &[u8], char)> for CsiCursorOp {
    fn from(
        (grid, modes, params, intermediates, action): (
            &mut TerminalGrid,
            &TerminalModes,
            &Params,
            &[u8],
            char,
        ),
    ) -> Self {
        if !intermediates.is_empty() {
            return Self;
        }
        let mut iter = params.iter();
        let p1 = iter.next().and_then(|s| s.first().copied()).unwrap_or(0) as usize;
        let p2 = iter.next().and_then(|s| s.first().copied()).unwrap_or(0) as usize;
        let alt = modes.alt_screen;
        let cols = usize::from(grid.cols);
        let (cur_row, cur_col) = if alt {
            (grid.alternate.cursor.row, grid.alternate.cursor.col)
        } else {
            (grid.primary.cursor.row, grid.primary.cursor.col)
        };
        match action {
            'A' => {
                let n = p1.max(1) as isize;
                let _ = GotoPos::from((grid, modes, cur_row as isize - n, cur_col));
            }
            'B' | 'e' => {
                let n = p1.max(1) as isize;
                let _ = GotoPos::from((grid, modes, cur_row as isize + n, cur_col));
            }
            'C' | 'a' => {
                let n = p1.max(1);
                let screen = if alt {
                    &mut grid.alternate
                } else {
                    &mut grid.primary
                };
                screen.cursor.col = cur_col.saturating_add(n).min(cols.saturating_sub(1));
                screen.cursor.wrap_pending = false;
            }
            'D' => {
                let n = p1.max(1);
                let screen = if alt {
                    &mut grid.alternate
                } else {
                    &mut grid.primary
                };
                screen.cursor.col = cur_col.saturating_sub(n);
                screen.cursor.wrap_pending = false;
            }
            'E' => {
                let n = p1.max(1) as isize;
                let _ = GotoPos::from((grid, modes, cur_row as isize + n, 0));
            }
            'F' => {
                let n = p1.max(1) as isize;
                let _ = GotoPos::from((grid, modes, cur_row as isize - n, 0));
            }
            'G' | '`' => {
                let target_col = p1.max(1) - 1;
                let _ = GotoPos::from((grid, modes, cur_row as isize, target_col));
            }
            'H' | 'f' => {
                let target_row = (p1.max(1) - 1) as isize;
                let target_col = p2.max(1) - 1;
                let _ = GotoPos::from((grid, modes, target_row, target_col));
            }
            'd' => {
                let target_row = (p1.max(1) - 1) as isize;
                let _ = GotoPos::from((grid, modes, target_row, cur_col));
            }
            _ => {}
        }
        Self
    }
}

#[derive(Clone, Copy)]
pub(super) struct CsiTabSaveOp;

impl From<(&mut TerminalGrid, &TerminalModes, &Params, &[u8], char)> for CsiTabSaveOp {
    fn from(
        (grid, modes, params, intermediates, action): (
            &mut TerminalGrid,
            &TerminalModes,
            &Params,
            &[u8],
            char,
        ),
    ) -> Self {
        if !intermediates.is_empty() {
            return Self;
        }
        let p1 = params
            .iter()
            .next()
            .and_then(|s| s.first().copied())
            .unwrap_or(0) as usize;
        let rows = usize::from(grid.rows);
        let cols = usize::from(grid.cols);
        let screen = if modes.alt_screen {
            &mut grid.alternate
        } else {
            &mut grid.primary
        };
        match action {
            'I' => {
                for _ in 0..p1.max(1) {
                    let col = screen.cursor.col;
                    if col + 1 >= cols {
                        break;
                    }
                    let mut next = cols.saturating_sub(1);
                    for c in (col + 1)..cols {
                        if grid.tab_stops.get(c).copied().unwrap_or(false) {
                            next = c;
                            break;
                        }
                    }
                    screen.cursor.col = next;
                }
            }
            'Z' => {
                for _ in 0..p1.max(1) {
                    let col = screen.cursor.col;
                    if col == 0 {
                        break;
                    }
                    let mut prev = col;
                    for c in (0..col).rev() {
                        if grid.tab_stops.get(c).copied().unwrap_or(false) {
                            prev = c;
                            break;
                        }
                    }
                    screen.cursor.col = prev;
                }
            }
            's' => {
                screen.saved_cursor = screen.cursor.clone();
            }
            'u' => {
                screen.cursor = screen.saved_cursor.clone();
                screen.cursor.row = screen.cursor.row.min(rows.saturating_sub(1));
                screen.cursor.col = screen.cursor.col.min(cols.saturating_sub(1));
            }
            _ => {}
        }
        Self
    }
}

#[derive(Clone, Copy)]
pub(super) struct CsiEditOp;

impl From<(&mut TerminalGrid, &TerminalModes, &Params, &[u8], char)> for CsiEditOp {
    fn from(
        (grid, modes, params, intermediates, action): (
            &mut TerminalGrid,
            &TerminalModes,
            &Params,
            &[u8],
            char,
        ),
    ) -> Self {
        if !intermediates.is_empty() {
            return Self;
        }
        let mut iter = params.iter();
        let p1 = iter.next().and_then(|s| s.first().copied()).unwrap_or(0);
        let p2 = iter.next().and_then(|s| s.first().copied()).unwrap_or(0);
        let alt = modes.alt_screen;
        let rows = usize::from(grid.rows);
        match action {
            'J' => {
                let _ = ClearScreen::from((grid, alt, p1));
            }
            'K' => {
                let _ = ClearLine::from((grid, alt, p1));
            }
            'X' => {
                let _ = EraseChars::from((grid, alt, usize::from(p1.max(1))));
            }
            '@' => {
                let _ = InsertChars::from((grid, alt, usize::from(p1.max(1))));
            }
            'P' => {
                let _ = DeleteChars::from((grid, alt, usize::from(p1.max(1))));
            }
            'L' => {
                let origin = if alt {
                    grid.alternate.cursor.row
                } else {
                    grid.primary.cursor.row
                };
                if origin >= grid.scroll_top && origin < grid.scroll_bottom {
                    let _ = ScrollDown::from((grid, alt, origin, usize::from(p1.max(1))));
                }
            }
            'M' => {
                let origin = if alt {
                    grid.alternate.cursor.row
                } else {
                    grid.primary.cursor.row
                };
                if origin >= grid.scroll_top && origin < grid.scroll_bottom {
                    let count = usize::from(p1.max(1)).min(rows - origin);
                    let _ = ScrollUp::from((grid, alt, origin, count));
                }
            }
            'S' => {
                let top = grid.scroll_top;
                let _ = ScrollUp::from((grid, alt, top, usize::from(p1.max(1))));
            }
            'T' => {
                let top = grid.scroll_top;
                let _ = ScrollDown::from((grid, alt, top, usize::from(p1.max(1))));
            }
            'g' => match p1 {
                0 => {
                    let col = if alt {
                        grid.alternate.cursor.col
                    } else {
                        grid.primary.cursor.col
                    };
                    if let Some(slot) = grid.tab_stops.get_mut(col) {
                        *slot = false;
                    }
                }
                3 => {
                    for slot in &mut grid.tab_stops {
                        *slot = false;
                    }
                }
                _ => {}
            },
            'r' => {
                let top = usize::from(p1.max(1));
                let bottom = if p2 == 0 { rows } else { usize::from(p2) };
                if top < bottom {
                    grid.scroll_top = (top - 1).min(rows);
                    grid.scroll_bottom = bottom.min(rows);
                    let _ = GotoPos::from((grid, modes, 0, 0));
                }
            }
            _ => {}
        }
        Self
    }
}

#[derive(Clone, Copy)]
struct PrivateModeApply;

impl From<(&mut TerminalGrid, &mut TerminalModes, u16, bool, Instant)> for PrivateModeApply {
    fn from(
        (grid, modes, code, enable, now): (
            &mut TerminalGrid,
            &mut TerminalModes,
            u16,
            bool,
            Instant,
        ),
    ) -> Self {
        match code {
            1 => modes.app_cursor_keys = enable,
            6 => {
                modes.origin = enable;
                if enable {
                    let _ = GotoPos::from((&mut *grid, &*modes, 0, 0));
                }
            }
            7 => modes.autowrap = enable,
            25 => modes.cursor_visible = enable,
            47 => {
                let _ = SwapAltScreen::from((&mut *grid, &mut *modes, enable));
            }
            1047 => {
                if !enable && modes.alt_screen {
                    let _ = ClearScreen::from((&mut *grid, true, 2));
                }
                let _ = SwapAltScreen::from((&mut *grid, &mut *modes, enable));
            }
            1048 => {
                let screen = if modes.alt_screen {
                    &mut grid.alternate
                } else {
                    &mut grid.primary
                };
                if enable {
                    screen.saved_cursor = screen.cursor.clone();
                } else {
                    screen.cursor = screen.saved_cursor.clone();
                }
            }
            1049 => {
                if enable {
                    if !modes.alt_screen {
                        grid.primary.saved_cursor = grid.primary.cursor.clone();
                        let _ = SwapAltScreen::from((&mut *grid, &mut *modes, true));
                    }
                } else if modes.alt_screen {
                    let _ = SwapAltScreen::from((&mut *grid, &mut *modes, false));
                    let rows = usize::from(grid.rows);
                    let cols = usize::from(grid.cols);
                    grid.primary.cursor = grid.primary.saved_cursor.clone();
                    grid.primary.cursor.row = grid.primary.cursor.row.min(rows.saturating_sub(1));
                    grid.primary.cursor.col = grid.primary.cursor.col.min(cols.saturating_sub(1));
                }
            }
            2004 => modes.bracketed_paste = enable,
            2026 => {
                modes.sync_output_2026 = enable;
                if enable {
                    if grid.sync_started_at.is_none() {
                        grid.sync_started_at = Some(now);
                    }
                } else {
                    grid.sync_started_at = None;
                }
            }
            2027 => modes.grapheme_clusters_2027 = enable,
            _ => {}
        }
        Self
    }
}

#[derive(Clone, Copy)]
pub(super) struct CsiModeOp;

impl
    From<(
        &mut TerminalGrid,
        &mut TerminalModes,
        &Params,
        &[u8],
        bool,
        Instant,
    )> for CsiModeOp
{
    fn from(
        (grid, modes, params, intermediates, enable, now): (
            &mut TerminalGrid,
            &mut TerminalModes,
            &Params,
            &[u8],
            bool,
            Instant,
        ),
    ) -> Self {
        let is_private = intermediates == b"?";
        if !is_private && !intermediates.is_empty() {
            return Self;
        }
        for sub in params.iter() {
            let Some(&code) = sub.first() else {
                continue;
            };
            if !is_private {
                match code {
                    4 => modes.insert = enable,
                    20 => modes.linefeed_newline = enable,
                    _ => {}
                }
                continue;
            }
            let _ = PrivateModeApply::from((&mut *grid, &mut *modes, code, enable, now));
        }
        Self
    }
}

#[derive(Clone, Copy)]
pub(super) struct CsiQueryOp;

impl From<(&mut TerminalGrid, &TerminalModes, &Params, &[u8], char)> for CsiQueryOp {
    fn from(
        (grid, modes, params, intermediates, action): (
            &mut TerminalGrid,
            &TerminalModes,
            &Params,
            &[u8],
            char,
        ),
    ) -> Self {
        let p1 = params
            .iter()
            .next()
            .and_then(|s| s.first().copied())
            .unwrap_or(0);
        match action {
            'n' if intermediates.is_empty() => match p1 {
                5 => grid.pending_replies.push(b"\x1b[0n".to_vec()),
                6 => {
                    let screen = if modes.alt_screen {
                        &grid.alternate
                    } else {
                        &grid.primary
                    };
                    let row = if modes.origin {
                        screen.cursor.row.saturating_sub(grid.scroll_top) + 1
                    } else {
                        screen.cursor.row + 1
                    };
                    let col = screen.cursor.col + 1;
                    grid.pending_replies
                        .push(format!("\x1b[{row};{col}R").into_bytes());
                }
                _ => {}
            },
            'c' => {
                if intermediates.is_empty() && p1 == 0 {
                    grid.pending_replies.push(b"\x1b[?6c".to_vec());
                } else if intermediates == b">" && p1 == 0 {
                    grid.pending_replies.push(b"\x1b[>0;0;1c".to_vec());
                }
            }
            _ => {}
        }
        Self
    }
}

#[derive(Clone, Copy)]
pub(super) struct CsiKittyOp;

impl From<(&mut TerminalGrid, &mut TerminalModes, &Params, &[u8])> for CsiKittyOp {
    fn from(
        (grid, modes, params, intermediates): (
            &mut TerminalGrid,
            &mut TerminalModes,
            &Params,
            &[u8],
        ),
    ) -> Self {
        let mut iter = params.iter();
        let p1 = iter.next().and_then(|s| s.first().copied()).unwrap_or(0);
        let p2 = iter.next().and_then(|s| s.first().copied()).unwrap_or(1);
        let stack = if modes.alt_screen {
            &mut grid.alternate.kitty_keyboard_stack
        } else {
            &mut grid.primary.kitty_keyboard_stack
        };
        match intermediates {
            b"?" => {
                let flags = stack.last().copied().unwrap_or(0);
                modes.kitty_keyboard_flags = flags;
                grid.pending_replies
                    .push(format!("\x1b[?{flags}u").into_bytes());
            }
            b">" => {
                let flags = (p1 & 0x1F) as u8;
                if stack.len() >= KITTY_KEYBOARD_MAX_STACK_DEPTH {
                    stack.remove(0);
                }
                stack.push(flags);
                modes.kitty_keyboard_flags = flags;
            }
            b"<" => {
                let count = usize::from(p1.max(1));
                let new_len = stack.len().saturating_sub(count);
                stack.truncate(new_len);
                modes.kitty_keyboard_flags = stack.last().copied().unwrap_or(0);
            }
            b"=" => {
                let flags = (p1 & 0x1F) as u8;
                let current = stack.last().copied().unwrap_or(0);
                let updated = match p2 {
                    2 => current | flags,
                    3 => current & !flags,
                    _ => flags,
                };
                if let Some(top) = stack.last_mut() {
                    *top = updated;
                } else {
                    stack.push(updated);
                }
                modes.kitty_keyboard_flags = updated;
            }
            _ => {}
        }
        Self
    }
}
