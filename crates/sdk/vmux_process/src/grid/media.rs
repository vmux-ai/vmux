use std::mem;
use std::str;

use bevy_ecs::prelude::Component;
use serde::{Deserialize, Serialize};

use super::buffer::DirtyAll;
use super::cell::TerminalGrid;

pub const DEFAULT_INLINE_IMAGE_BUDGET_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_APC_BUFFER_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_KITTY_CHUNK_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum InlineImageFormat {
    KittyGraphics,
    Sixel,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InlineImage {
    pub image_id: u32,
    pub format: InlineImageFormat,
    pub width: u32,
    pub height: u32,
    pub rgba_bytes: Vec<u8>,
    pub sequence: u64,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct InlineImageAnchor {
    pub row: u16,
    pub col: u16,
    pub cell_cols: u16,
    pub cell_rows: u16,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct InlineImageBudget {
    pub max_total_bytes: usize,
}

impl Default for InlineImageBudget {
    fn default() -> Self {
        Self {
            max_total_bytes: DEFAULT_INLINE_IMAGE_BUDGET_BYTES,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingInlineImage {
    pub image_id: u32,
    pub format: InlineImageFormat,
    pub width: u32,
    pub height: u32,
    pub rgba_bytes: Vec<u8>,
    pub anchor: InlineImageAnchor,
    pub sequence: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PendingImageDelete {
    pub before_sequence: u64,
    pub image_id: Option<u32>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct KittyTransferState {
    pub(super) active: bool,
    pub(super) action: u8,
    pub(super) format: u32,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) image_id: u32,
    pub(super) cols: Option<u16>,
    pub(super) rows: Option<u16>,
    pub(super) quiet: u8,
    pub(super) overflowed: bool,
    pub(super) base64_payload: Vec<u8>,
}

#[derive(Clone, Copy, Default)]
struct KittyParams {
    action: Option<u8>,
    format: Option<u32>,
    width: Option<u32>,
    height: Option<u32>,
    image_id: Option<u32>,
    more: u8,
    cols: Option<u16>,
    rows: Option<u16>,
    delete_selector: Option<u8>,
    quiet: Option<u8>,
}

impl From<&[u8]> for KittyParams {
    fn from(control: &[u8]) -> Self {
        let mut parsed = Self::default();
        let Ok(text) = str::from_utf8(control) else {
            return parsed;
        };
        for pair in text.split(',') {
            let Some((key, value)) = pair.split_once('=') else {
                continue;
            };
            match key {
                "a" => parsed.action = value.as_bytes().first().copied(),
                "f" => parsed.format = value.parse::<u32>().ok(),
                "s" => parsed.width = value.parse::<u32>().ok(),
                "v" => parsed.height = value.parse::<u32>().ok(),
                "i" => parsed.image_id = value.parse::<u32>().ok(),
                "m" => parsed.more = value.parse::<u8>().unwrap_or(0),
                "c" => parsed.cols = value.parse::<u16>().ok(),
                "r" => parsed.rows = value.parse::<u16>().ok(),
                "d" => parsed.delete_selector = value.as_bytes().first().copied(),
                "q" => parsed.quiet = value.parse::<u8>().ok(),
                _ => {}
            }
        }
        parsed
    }
}

#[derive(Clone, Copy)]
pub(super) struct DecodeBase64;

impl From<(&[u8], &mut Vec<u8>, &mut bool)> for DecodeBase64 {
    fn from((input, out, ok): (&[u8], &mut Vec<u8>, &mut bool)) -> Self {
        out.clear();
        *ok = true;
        let mut buf = [0u8; 4];
        let mut len = 0usize;
        let mut saw_pad = false;
        for &byte in input {
            if byte == b' ' || byte == b'\n' || byte == b'\r' || byte == b'\t' {
                continue;
            }
            if byte == b'=' {
                saw_pad = true;
                continue;
            }
            if saw_pad {
                *ok = false;
                return Self;
            }
            let val = match byte {
                b'A'..=b'Z' => byte - b'A',
                b'a'..=b'z' => byte - b'a' + 26,
                b'0'..=b'9' => byte - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => {
                    *ok = false;
                    return Self;
                }
            };
            buf[len] = val;
            len += 1;
            if len == 4 {
                out.push((buf[0] << 2) | (buf[1] >> 4));
                out.push((buf[1] << 4) | (buf[2] >> 2));
                out.push((buf[2] << 6) | buf[3]);
                len = 0;
            }
        }
        if len == 1 {
            *ok = false;
        } else if len == 2 {
            out.push((buf[0] << 2) | (buf[1] >> 4));
        } else if len == 3 {
            out.push((buf[0] << 2) | (buf[1] >> 4));
            out.push((buf[1] << 4) | (buf[2] >> 2));
        }
        Self
    }
}

#[derive(Clone, Copy)]
struct KittyReplyPush;

impl From<(&mut TerminalGrid, u32, u8, bool)> for KittyReplyPush {
    fn from((grid, image_id, quiet, is_ok): (&mut TerminalGrid, u32, u8, bool)) -> Self {
        if is_ok {
            if quiet == 0 && image_id > 0 {
                grid.pending_replies
                    .push(format!("\x1b_Gi={image_id};OK\x1b\\").into_bytes());
            }
        } else if quiet < 2 {
            if image_id > 0 {
                grid.pending_replies
                    .push(format!("\x1b_Gi={image_id};EINVAL:invalid image\x1b\\").into_bytes());
            } else {
                grid.pending_replies
                    .push(b"\x1b_G;EINVAL:invalid image\x1b\\".to_vec());
            }
        }
        Self
    }
}

#[derive(Clone, Copy)]
struct ConvertKittyPixels;

impl From<(u32, usize, Vec<u8>, &mut Option<Vec<u8>>)> for ConvertKittyPixels {
    fn from(
        (format, pixels, mut decoded, out): (u32, usize, Vec<u8>, &mut Option<Vec<u8>>),
    ) -> Self {
        *out = match format {
            24 => {
                let Some(needed) = pixels.checked_mul(3) else {
                    return Self;
                };
                if decoded.len() < needed {
                    return Self;
                }
                let mut rgba = Vec::with_capacity(pixels.saturating_mul(4));
                for rgb in decoded[..needed].chunks_exact(3) {
                    rgba.push(rgb[0]);
                    rgba.push(rgb[1]);
                    rgba.push(rgb[2]);
                    rgba.push(255);
                }
                Some(rgba)
            }
            32 => {
                let Some(needed) = pixels.checked_mul(4) else {
                    return Self;
                };
                if decoded.len() < needed {
                    return Self;
                }
                decoded.truncate(needed);
                Some(decoded)
            }
            _ => None,
        };
        Self
    }
}

#[derive(Clone, Copy)]
struct FinalizeKittyImage;

impl From<(&mut TerminalGrid, bool, &mut KittyTransferState)> for FinalizeKittyImage {
    fn from((grid, alt_screen, state): (&mut TerminalGrid, bool, &mut KittyTransferState)) -> Self {
        let transfer = mem::take(state);
        if transfer.overflowed {
            let _ = KittyReplyPush::from((grid, transfer.image_id, transfer.quiet, false));
            return Self;
        }
        let mut decoded = Vec::new();
        let mut valid_b64 = false;
        let _ = DecodeBase64::from((
            transfer.base64_payload.as_slice(),
            &mut decoded,
            &mut valid_b64,
        ));
        let Some(pixels) = transfer
            .width
            .checked_mul(transfer.height)
            .and_then(|p| usize::try_from(p).ok())
        else {
            let _ = KittyReplyPush::from((grid, transfer.image_id, transfer.quiet, false));
            return Self;
        };
        if !valid_b64 || pixels == 0 {
            let _ = KittyReplyPush::from((grid, transfer.image_id, transfer.quiet, false));
            return Self;
        }
        let mut rgba_opt = None;
        let _ = ConvertKittyPixels::from((transfer.format, pixels, decoded, &mut rgba_opt));
        let Some(rgba_bytes) = rgba_opt else {
            let _ = KittyReplyPush::from((grid, transfer.image_id, transfer.quiet, false));
            return Self;
        };
        let screen = if alt_screen {
            &grid.alternate
        } else {
            &grid.primary
        };
        let row = screen.cursor.row.min(usize::from(u16::MAX)) as u16;
        let col = screen.cursor.col.min(usize::from(u16::MAX)) as u16;
        let (cell_cols, cell_rows) = if transfer.action == b'T' {
            (
                transfer.cols.unwrap_or_else(|| {
                    transfer.width.div_ceil(8).clamp(1, u32::from(u16::MAX)) as u16
                }),
                transfer.rows.unwrap_or_else(|| {
                    transfer.height.div_ceil(16).clamp(1, u32::from(u16::MAX)) as u16
                }),
            )
        } else {
            (transfer.cols.unwrap_or(0), transfer.rows.unwrap_or(0))
        };
        grid.image_sequence = grid.image_sequence.saturating_add(1);
        let sequence = grid.image_sequence;
        grid.pending_images.push(PendingInlineImage {
            image_id: transfer.image_id,
            format: InlineImageFormat::KittyGraphics,
            width: transfer.width,
            height: transfer.height,
            rgba_bytes,
            anchor: InlineImageAnchor {
                row,
                col,
                cell_cols,
                cell_rows,
            },
            sequence,
        });
        let _ = DirtyAll::from(&mut *grid);
        let _ = KittyReplyPush::from((grid, transfer.image_id, transfer.quiet, true));
        Self
    }
}

#[derive(Clone, Copy)]
pub(super) struct DispatchKittyApc;

impl From<(&mut TerminalGrid, bool, &mut KittyTransferState, &[u8])> for DispatchKittyApc {
    fn from(
        (grid, alt_screen, state, body): (&mut TerminalGrid, bool, &mut KittyTransferState, &[u8]),
    ) -> Self {
        let (control, payload) = match body.iter().position(|&b| b == b';') {
            Some(pos) => (&body[..pos], &body[pos + 1..]),
            None => (body, &[][..]),
        };
        let params = KittyParams::from(control);
        if params.action == Some(b'd') {
            *state = KittyTransferState::default();
            let selector = params.delete_selector.unwrap_or(b'a');
            match selector {
                b'a' | b'A' => {
                    grid.pending_image_deletes.push(PendingImageDelete {
                        before_sequence: grid.image_sequence,
                        image_id: None,
                    });
                }
                b'i' | b'I' => {
                    if let Some(id) = params.image_id
                        && id > 0
                    {
                        grid.pending_image_deletes.push(PendingImageDelete {
                            before_sequence: grid.image_sequence,
                            image_id: Some(id),
                        });
                    }
                }
                _ => {}
            }
            return Self;
        }
        if !state.active {
            let action = params.action.unwrap_or(b't');
            if action != b't' && action != b'T' {
                return Self;
            }
            state.active = true;
            state.action = action;
            state.format = params.format.unwrap_or(32);
            state.width = params.width.unwrap_or(0);
            state.height = params.height.unwrap_or(0);
            state.image_id = params.image_id.unwrap_or(0);
            state.cols = params.cols;
            state.rows = params.rows;
            state.quiet = params.quiet.unwrap_or(0);
            state.overflowed = false;
            state.base64_payload.clear();
        }
        if let Some(quiet) = params.quiet {
            state.quiet = quiet;
        }
        if !state.overflowed {
            if state.base64_payload.len().saturating_add(payload.len()) > MAX_KITTY_CHUNK_BYTES {
                state.overflowed = true;
                state.base64_payload.clear();
            } else {
                state.base64_payload.extend_from_slice(payload);
            }
        }
        if params.more == 0 {
            let _ = FinalizeKittyImage::from((grid, alt_screen, state));
        }
        Self
    }
}
