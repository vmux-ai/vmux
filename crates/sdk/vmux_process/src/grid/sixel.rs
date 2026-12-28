use std::mem;

use super::buffer::DirtyAll;
use super::cell::TerminalGrid;
use super::media::{
    InlineImageAnchor, InlineImageFormat, MAX_KITTY_CHUNK_BYTES, PendingInlineImage,
};

pub const MAX_SIXEL_DIM: usize = 4096;
pub const MAX_SIXEL_COLORS: usize = 256;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum SixelCmd {
    #[default]
    None,
    Color,
    Raster,
    Repeat,
}

#[derive(Clone, Debug)]
pub(super) struct SixelDecoderState {
    pub(super) active: bool,
    palette: Vec<[u8; 4]>,
    active_color: usize,
    cursor_x: usize,
    cursor_y: usize,
    max_x: usize,
    max_y: usize,
    raster_w: usize,
    raster_h: usize,
    repeat: usize,
    cmd: SixelCmd,
    params: Vec<usize>,
    current_param: usize,
    has_digits: bool,
    rows: Vec<Vec<[u8; 4]>>,
    overflowed: bool,
}

impl Default for SixelDecoderState {
    fn default() -> Self {
        Self {
            active: false,
            palette: Vec::new(),
            active_color: 0,
            cursor_x: 0,
            cursor_y: 0,
            max_x: 0,
            max_y: 0,
            raster_w: 0,
            raster_h: 0,
            repeat: 0,
            cmd: SixelCmd::None,
            params: Vec::new(),
            current_param: 0,
            has_digits: false,
            rows: Vec::new(),
            overflowed: false,
        }
    }
}

#[derive(Clone, Copy)]
struct DefaultPaletteFill;

impl From<&mut Vec<[u8; 4]>> for DefaultPaletteFill {
    fn from(palette: &mut Vec<[u8; 4]>) -> Self {
        palette.clear();
        palette.resize(MAX_SIXEL_COLORS, [255, 255, 255, 255]);
        let defaults: [[u8; 4]; 16] = [
            [0, 0, 0, 255],
            [51, 51, 204, 255],
            [204, 51, 51, 255],
            [51, 204, 51, 255],
            [204, 51, 204, 255],
            [51, 204, 204, 255],
            [204, 204, 51, 255],
            [135, 135, 135, 255],
            [66, 66, 66, 255],
            [84, 84, 255, 255],
            [255, 84, 84, 255],
            [84, 255, 84, 255],
            [255, 84, 255, 255],
            [84, 255, 255, 255],
            [255, 255, 84, 255],
            [255, 255, 255, 255],
        ];
        for (idx, color) in defaults.iter().enumerate() {
            palette[idx] = *color;
        }
        Self
    }
}

#[derive(Clone, Copy)]
struct CommitSixelCmd;

impl From<&mut SixelDecoderState> for CommitSixelCmd {
    fn from(state: &mut SixelDecoderState) -> Self {
        if state.cmd == SixelCmd::None {
            return Self;
        }
        if state.has_digits || !state.params.is_empty() {
            state.params.push(state.current_param);
        }
        match state.cmd {
            SixelCmd::None => {}
            SixelCmd::Color => {
                if let Some(&reg) = state.params.first() {
                    let slot = reg % MAX_SIXEL_COLORS;
                    state.active_color = slot;
                    if state.params.len() >= 5 && state.params[1] == 2 {
                        let r = ((state.params[2].min(100) * 255 + 50) / 100) as u8;
                        let g = ((state.params[3].min(100) * 255 + 50) / 100) as u8;
                        let b = ((state.params[4].min(100) * 255 + 50) / 100) as u8;
                        if let Some(entry) = state.palette.get_mut(slot) {
                            *entry = [r, g, b, 255];
                        }
                    }
                }
            }
            SixelCmd::Raster => {
                if state.params.len() >= 4 {
                    state.raster_w = state.params[2].min(MAX_SIXEL_DIM);
                    state.raster_h = state.params[3].min(MAX_SIXEL_DIM);
                }
            }
            SixelCmd::Repeat => {
                state.repeat = state
                    .params
                    .first()
                    .copied()
                    .unwrap_or(0)
                    .min(MAX_SIXEL_DIM);
            }
        }
        state.cmd = SixelCmd::None;
        state.params.clear();
        state.current_param = 0;
        state.has_digits = false;
        Self
    }
}

#[derive(Clone, Copy)]
struct PaintSixelData;

impl From<(&mut SixelDecoderState, u8)> for PaintSixelData {
    fn from((state, byte): (&mut SixelDecoderState, u8)) -> Self {
        if state.overflowed {
            state.repeat = 0;
            return Self;
        }
        let bits = byte - 0x3F;
        let count = state.repeat.max(1);
        state.repeat = 0;
        let color = state
            .palette
            .get(state.active_color)
            .copied()
            .unwrap_or([255, 255, 255, 255]);
        let target_x = state.cursor_x.saturating_add(count).min(MAX_SIXEL_DIM);
        let band_end = state.cursor_y.saturating_add(6).min(MAX_SIXEL_DIM);
        let new_w = state.max_x.max(target_x);
        let new_h = state.max_y.max(band_end);
        let est_bytes = new_w.saturating_mul(new_h).saturating_mul(4);
        if est_bytes > MAX_KITTY_CHUNK_BYTES {
            state.overflowed = true;
            state.rows.clear();
            return Self;
        }
        if state.cursor_x < target_x && state.cursor_y < MAX_SIXEL_DIM {
            state.max_x = new_w;
            state.max_y = new_h;
            if bits != 0 {
                if state.rows.len() < band_end {
                    state.rows.resize_with(band_end, Vec::new);
                }
                for bit in 0..6usize {
                    if (bits & (1u8 << bit)) == 0 {
                        continue;
                    }
                    let py = state.cursor_y + bit;
                    if py >= MAX_SIXEL_DIM {
                        break;
                    }
                    let row = &mut state.rows[py];
                    if row.len() < target_x {
                        row.resize(target_x, [0, 0, 0, 0]);
                    }
                    for pixel in &mut row[state.cursor_x..target_x] {
                        *pixel = color;
                    }
                }
            }
            state.cursor_x = target_x;
        }
        Self
    }
}

#[derive(Clone, Copy)]
pub(super) struct SixelHook;

impl From<&mut SixelDecoderState> for SixelHook {
    fn from(state: &mut SixelDecoderState) -> Self {
        *state = SixelDecoderState::default();
        let _ = DefaultPaletteFill::from(&mut state.palette);
        state.active = true;
        Self
    }
}

#[derive(Clone, Copy)]
pub(super) struct SixelPut;

impl From<(&mut SixelDecoderState, u8)> for SixelPut {
    fn from((state, byte): (&mut SixelDecoderState, u8)) -> Self {
        if !state.active {
            return Self;
        }
        if state.cmd != SixelCmd::None {
            if byte.is_ascii_digit() {
                state.current_param = state
                    .current_param
                    .saturating_mul(10)
                    .saturating_add(usize::from(byte - b'0'));
                state.has_digits = true;
                return Self;
            }
            if byte == b';' {
                state.params.push(state.current_param);
                state.current_param = 0;
                state.has_digits = false;
                return Self;
            }
            let _ = CommitSixelCmd::from(&mut *state);
        }
        match byte {
            b'#' => {
                state.repeat = 0;
                state.cmd = SixelCmd::Color;
            }
            b'"' => {
                state.repeat = 0;
                state.cmd = SixelCmd::Raster;
            }
            b'!' => {
                state.repeat = 0;
                state.cmd = SixelCmd::Repeat;
            }
            b'$' => {
                state.repeat = 0;
                state.cursor_x = 0;
            }
            b'-' => {
                state.repeat = 0;
                state.cursor_x = 0;
                state.cursor_y = state.cursor_y.saturating_add(6).min(MAX_SIXEL_DIM);
            }
            0x3F..=0x7E => {
                let _ = PaintSixelData::from((state, byte));
            }
            _ => {}
        }
        Self
    }
}

#[derive(Clone, Copy)]
pub(super) struct SixelUnhook;

impl From<(&mut SixelDecoderState, &mut TerminalGrid, bool)> for SixelUnhook {
    fn from((state, grid, alt_screen): (&mut SixelDecoderState, &mut TerminalGrid, bool)) -> Self {
        if !state.active {
            return Self;
        }
        let _ = CommitSixelCmd::from(&mut *state);
        let finished = mem::take(state);
        if finished.overflowed {
            return Self;
        }
        let width = finished.max_x.max(finished.raster_w).min(MAX_SIXEL_DIM);
        let height = finished.max_y.max(finished.raster_h).min(MAX_SIXEL_DIM);
        if width == 0 || height == 0 {
            return Self;
        }
        let Some(total_bytes) = width.checked_mul(height).and_then(|p| p.checked_mul(4)) else {
            return Self;
        };
        if total_bytes > MAX_KITTY_CHUNK_BYTES {
            return Self;
        }
        let mut rgba_bytes = vec![0u8; total_bytes];
        for (y, row) in finished.rows.iter().enumerate().take(height) {
            let row_offset = y * width * 4;
            for (x, pixel) in row.iter().enumerate().take(width) {
                let idx = row_offset + x * 4;
                rgba_bytes[idx..idx + 4].copy_from_slice(pixel);
            }
        }
        let screen = if alt_screen {
            &grid.alternate
        } else {
            &grid.primary
        };
        let row = screen.cursor.row.min(usize::from(u16::MAX)) as u16;
        let col = screen.cursor.col.min(usize::from(u16::MAX)) as u16;
        let width_u32 = width as u32;
        let height_u32 = height as u32;
        let cell_cols = width_u32.div_ceil(8).clamp(1, u32::from(u16::MAX)) as u16;
        let cell_rows = height_u32.div_ceil(16).clamp(1, u32::from(u16::MAX)) as u16;
        grid.image_sequence = grid.image_sequence.saturating_add(1);
        let sequence = grid.image_sequence;
        grid.pending_images.push(PendingInlineImage {
            image_id: 0,
            format: InlineImageFormat::Sixel,
            width: width_u32,
            height: height_u32,
            rgba_bytes,
            anchor: InlineImageAnchor {
                row,
                col,
                cell_cols,
                cell_rows,
            },
            sequence,
        });
        let _ = DirtyAll::from(grid);
        Self
    }
}
