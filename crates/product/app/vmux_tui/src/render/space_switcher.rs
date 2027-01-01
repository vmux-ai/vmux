use std::fmt::Write as _;

use vmux_shell::state::LayoutUiState;

use crate::session::{SpacePickerModal, SpacePickerMode};
use crate::theme::{
    AnsiBold, AnsiFgBg, AnsiFgBgBold, AnsiMuted, AnsiPrimary, AnsiText, DisplayWidth, HeaderRow,
    SurfaceRow, Theme, TruncatedText,
};
use crate::world::Rect;

use super::SanitizedTerminalText;

pub(super) struct SpaceSwitcherCanvas<'a> {
    pub(super) out: &'a mut String,
    pub(super) theme: Theme,
    pub(super) ws: Rect,
    pub(super) ui: &'a LayoutUiState,
    pub(super) picker: &'a SpacePickerModal,
}

impl From<SpaceSwitcherCanvas<'_>> for () {
    fn from(canvas: SpaceSwitcherCanvas<'_>) -> Self {
        let SpaceSwitcherCanvas {
            out,
            theme,
            ws,
            ui,
            picker,
        } = canvas;
        if ws.w < 6 || ws.h < 4 {
            return;
        }
        let selected = picker.selected;
        let spaces = &ui.spaces.spaces;
        let max_w = ws.w.saturating_sub(2).max(4);
        let box_w = ws.w.saturating_sub(4).clamp(38, 64).min(max_w);
        let list_len = spaces.len().clamp(1, 10) as u16;
        let box_h = (list_len + 4).min(ws.h);
        let bx = ws.x + ws.w.saturating_sub(box_w) / 2;
        let by = ws.y + ws.h.saturating_sub(box_h) / 2;
        let inner = usize::from(box_w.saturating_sub(2));
        let p = theme.palette;
        let bdr = |s: &str| String::from(AnsiFgBg(theme, p.primary, p.header, s));
        let hdr = |s: &str| String::from(HeaderRow(theme, s, inner));
        let pri = |s: &str| String::from(AnsiPrimary(theme, s));
        let muted = |s: &str| String::from(AnsiMuted(theme, s));
        let title = String::from(TruncatedText(" Spaces ", inner.saturating_sub(1)));
        let fill = inner.saturating_sub(1 + DisplayWidth::from(&title).0);
        let top_right = format!("{}╮", "─".repeat(fill));
        let _ = write!(
            out,
            "\x1b[{by};{bx}H{}{}{}",
            bdr("╭─"),
            String::from(AnsiFgBgBold(theme, p.fg, p.header, &title)),
            bdr(&top_right)
        );
        let max_items = usize::from(box_h.saturating_sub(4)).max(1);
        let start = selected.saturating_sub(max_items / 2);
        let footer_line = match &picker.mode {
            SpacePickerMode::Browse => {
                muted(" ↑↓ move · ↵ switch · n new · r rename · x del · esc")
            }
            SpacePickerMode::Create { draft } => {
                let clean = String::from(SanitizedTerminalText(draft));
                format!(" {} {clean}█", pri("New space:"))
            }
            SpacePickerMode::Rename { draft, .. } => {
                let clean = String::from(SanitizedTerminalText(draft));
                format!(" {} {clean}█", pri("Rename:"))
            }
        };
        let edge = bdr("│");
        for row_idx in 0..box_h.saturating_sub(2) {
            let y = by + 1 + row_idx;
            let content = if row_idx == box_h.saturating_sub(3) {
                hdr(&footer_line)
            } else if let Some(space) = spaces.get(start + usize::from(row_idx)) {
                let is_sel = start + usize::from(row_idx) == selected;
                let dot = if space.is_active {
                    pri("●")
                } else {
                    muted("○")
                };
                let cursor = if is_sel { pri("›") } else { " ".into() };
                let clean_name = String::from(SanitizedTerminalText(&space.name));
                let clean_dir = String::from(SanitizedTerminalText(&space.startup_dir));
                let label = if is_sel {
                    String::from(AnsiBold(theme, &clean_name))
                } else {
                    String::from(AnsiText(theme, &clean_name))
                };
                let raw = format!(" {cursor} {dot} {label}  {}", muted(&clean_dir));
                if is_sel {
                    String::from(SurfaceRow(theme, &raw, inner))
                } else {
                    hdr(&raw)
                }
            } else {
                hdr("")
            };
            let right_x = bx + box_w.saturating_sub(1);
            let _ = write!(
                out,
                "\x1b[{y};{bx}H{edge}{content}\x1b[{y};{right_x}H{edge}"
            );
        }
        let bottom_y = by + box_h.saturating_sub(1);
        let bottom = format!("╰{}╯", "─".repeat(inner));
        let _ = write!(out, "\x1b[{bottom_y};{bx}H{}", bdr(&bottom));
    }
}
