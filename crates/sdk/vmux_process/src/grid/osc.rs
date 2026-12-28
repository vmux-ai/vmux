use std::str;

use super::cell::{
    ActiveHyperlink, CellFlags, CommandBlockPhase, Osc133Signal, PendingHyperlink, TerminalGrid,
};
use super::media::DecodeBase64;

const MAX_OSC52_BASE64_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Copy)]
pub(crate) struct FlushActiveHyperlink;

impl From<&mut TerminalGrid> for FlushActiveHyperlink {
    fn from(grid: &mut TerminalGrid) -> Self {
        if let Some(active) = grid.active_hyperlink.take()
            && active.has_cells
            && active.end_col > active.start_col
        {
            grid.pending_hyperlinks.push(PendingHyperlink {
                row: active.row,
                start_col: active.start_col,
                end_col: active.end_col,
                url: active.url,
                id: active.id,
            });
        }
        Self
    }
}

#[derive(Clone, Copy)]
pub(super) struct ExtendHyperlink;

impl From<(&mut TerminalGrid, bool, usize, usize, u8)> for ExtendHyperlink {
    fn from(
        (grid, alt_screen, row_idx, col_idx, width): (&mut TerminalGrid, bool, usize, usize, u8),
    ) -> Self {
        if grid.active_hyperlink.is_none() {
            return Self;
        }
        let abs_row = if alt_screen {
            row_idx
        } else {
            grid.scrollback_evicted + grid.scrollback.len() + row_idx
        };
        let end_col = col_idx + usize::from(width);
        let mut flush_old = None;
        if let Some(active) = grid.active_hyperlink.as_mut() {
            if !active.has_cells {
                active.row = abs_row;
                active.start_col = col_idx;
                active.end_col = end_col;
                active.has_cells = true;
            } else if active.row == abs_row && col_idx == active.end_col {
                active.end_col = end_col;
            } else {
                if active.end_col > active.start_col {
                    flush_old = Some(PendingHyperlink {
                        row: active.row,
                        start_col: active.start_col,
                        end_col: active.end_col,
                        url: active.url.clone(),
                        id: active.id.clone(),
                    });
                }
                active.row = abs_row;
                active.start_col = col_idx;
                active.end_col = end_col;
                active.has_cells = true;
            }
        }
        if let Some(span) = flush_old {
            grid.pending_hyperlinks.push(span);
        }
        Self
    }
}

#[derive(Clone, Copy)]
pub(super) struct OscDispatch;

impl From<(&mut TerminalGrid, bool, &[&[u8]])> for OscDispatch {
    fn from((grid, alt_screen, params): (&mut TerminalGrid, bool, &[&[u8]])) -> Self {
        let Some(kind) = params.first().copied() else {
            return Self;
        };
        match kind {
            b"0" | b"2" => {
                let mut joined = Vec::new();
                for (index, part) in params[1..].iter().enumerate() {
                    if index > 0 {
                        joined.push(b';');
                    }
                    joined.extend_from_slice(part);
                }
                if let Ok(title) = str::from_utf8(&joined) {
                    let owned = title.to_string();
                    grid.title = Some(owned.clone());
                    grid.pending_titles.push(owned);
                }
            }
            b"8" => {
                let _ = Osc8Apply::from((grid, alt_screen, &params[1..]));
            }
            b"52" => {
                let _ = Osc52Apply::from((grid, &params[1..]));
            }
            b"133" => {
                let _ = Osc133Apply::from((grid, alt_screen, &params[1..]));
            }
            _ => {}
        }
        Self
    }
}

#[derive(Clone, Copy)]
struct Osc8Apply;

impl From<(&mut TerminalGrid, bool, &[&[u8]])> for Osc8Apply {
    fn from((grid, alt_screen, params): (&mut TerminalGrid, bool, &[&[u8]])) -> Self {
        let _ = FlushActiveHyperlink::from(&mut *grid);
        let mut uri_bytes = Vec::new();
        if params.len() >= 2 {
            for (index, part) in params[1..].iter().enumerate() {
                if index > 0 {
                    uri_bytes.push(b';');
                }
                uri_bytes.extend_from_slice(part);
            }
        }
        let Ok(uri) = str::from_utf8(&uri_bytes) else {
            return Self;
        };
        if uri.is_empty() {
            return Self;
        }
        let mut id = None;
        if let Some(raw_params) = params.first().and_then(|p| str::from_utf8(p).ok()) {
            for pair in raw_params.split(':') {
                if let Some(value) = pair.strip_prefix("id=")
                    && !value.is_empty()
                {
                    id = Some(value.to_string());
                }
            }
        }
        let screen = if alt_screen {
            &grid.alternate
        } else {
            &grid.primary
        };
        let abs_row = if alt_screen {
            screen.cursor.row
        } else {
            grid.scrollback_evicted + grid.scrollback.len() + screen.cursor.row
        };
        grid.active_hyperlink = Some(ActiveHyperlink {
            url: uri.to_string(),
            id,
            row: abs_row,
            start_col: screen.cursor.col,
            end_col: screen.cursor.col,
            has_cells: false,
        });
        Self
    }
}

#[derive(Clone, Copy)]
struct Osc52Apply;

impl From<(&mut TerminalGrid, &[&[u8]])> for Osc52Apply {
    fn from((grid, params): (&mut TerminalGrid, &[&[u8]])) -> Self {
        let Some(payload) = params.get(1).copied() else {
            return Self;
        };
        if payload == b"?" || payload.len() > MAX_OSC52_BASE64_BYTES {
            return Self;
        }
        let mut decoded = Vec::new();
        let mut ok = false;
        let _ = DecodeBase64::from((payload, &mut decoded, &mut ok));
        if ok && let Ok(text) = String::from_utf8(decoded) {
            grid.pending_clipboard_writes.push(text);
        }
        Self
    }
}

#[derive(Clone, Copy)]
struct Osc133Apply;

impl From<(&mut TerminalGrid, bool, &[&[u8]])> for Osc133Apply {
    fn from((grid, alt_screen, params): (&mut TerminalGrid, bool, &[&[u8]])) -> Self {
        let Some(marker) = params.first().copied() else {
            return Self;
        };
        let screen = if alt_screen {
            &grid.alternate
        } else {
            &grid.primary
        };
        let abs_row = if alt_screen {
            screen.cursor.row
        } else {
            grid.scrollback_evicted + grid.scrollback.len() + screen.cursor.row
        };
        let col = screen.cursor.col;
        let (phase, exit_code) = match marker {
            b"A" => (CommandBlockPhase::Prompt, None),
            b"B" => (CommandBlockPhase::Input, None),
            b"C" => (CommandBlockPhase::Output, None),
            b"D" => {
                let mut code = None;
                for param in &params[1..] {
                    if let Ok(text) = str::from_utf8(param) {
                        let trimmed = text.trim();
                        if let Ok(parsed) = trimmed.parse::<i32>() {
                            code = Some(parsed);
                            break;
                        }
                        if let Some(rest) = trimmed
                            .strip_prefix("exit_code=")
                            .or_else(|| trimmed.strip_prefix("err="))
                            && let Ok(parsed) = rest.parse::<i32>()
                        {
                            code = Some(parsed);
                            break;
                        }
                    }
                }
                (CommandBlockPhase::Completed, code)
            }
            _ => return Self,
        };
        grid.pending_osc133.push(Osc133Signal {
            phase,
            row: abs_row,
            col,
            exit_code,
        });
        Self
    }
}

#[derive(Clone, Copy)]
pub(super) struct CommandTextFill;

impl From<(&TerminalGrid, usize, usize, usize, usize, &mut String)> for CommandTextFill {
    fn from(
        (grid, start_row, start_col, end_row, end_col, out): (
            &TerminalGrid,
            usize,
            usize,
            usize,
            usize,
            &mut String,
        ),
    ) -> Self {
        out.clear();
        if end_row < start_row {
            return Self;
        }
        let base_row = grid.scrollback_evicted;
        let sb_len = grid.scrollback.len();
        let mut lines = Vec::new();
        for abs_row in start_row..=end_row {
            if abs_row < base_row {
                continue;
            }
            let rel = abs_row - base_row;
            let row_ref = if rel < sb_len {
                grid.scrollback.get(rel)
            } else {
                grid.primary.rows.get(rel - sb_len)
            };
            let Some(row) = row_ref else {
                continue;
            };
            let col_lo = if abs_row == start_row { start_col } else { 0 };
            let col_hi = if abs_row == end_row {
                if end_row > start_row && end_col == 0 {
                    0
                } else {
                    end_col.min(row.cells.len())
                }
            } else {
                row.cells.len()
            };
            if col_lo >= col_hi {
                continue;
            }
            let mut text = String::new();
            for cell in &row.cells[col_lo..col_hi] {
                if (cell.flags
                    & (CellFlags::WIDE_CHAR_SPACER | CellFlags::LEADING_WIDE_CHAR_SPACER))
                    != CellFlags::EMPTY
                {
                    continue;
                }
                text.push(cell.ch);
                if let Some(zw) = &cell.zerowidth {
                    for &extra in zw {
                        text.push(extra);
                    }
                }
            }
            lines.push(text.trim_end().to_string());
        }
        *out = lines.join("\n").trim().to_string();
        Self
    }
}
