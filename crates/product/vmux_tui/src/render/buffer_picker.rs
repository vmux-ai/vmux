use std::fmt::Write as _;

use crate::input::{TuiCopyModePrompt, TuiCopyModePromptKind};
use crate::theme::Theme;
use crate::world::Rect;

use super::SanitizedTerminalText;

pub(crate) struct PasteBufferRow {
    pub(crate) name: String,
    pub(crate) bytes: usize,
    pub(crate) preview: String,
}

impl PasteBufferRow {
    pub(crate) fn from_ordered<'a>(
        items: impl Iterator<Item = (u32, &'a str, &'a str)>,
    ) -> Vec<Self> {
        let mut ordered: Vec<(u32, &'a str, &'a str)> = items.collect();
        ordered.sort_by_key(|(order, _, _)| *order);
        ordered
            .into_iter()
            .map(|(_, name, content)| Self {
                name: name.to_string(),
                bytes: content.len(),
                preview: vmux_terminal::PasteBufferPreview(content).truncate(48),
            })
            .collect()
    }
}

pub(super) struct CopyModePromptRenderer<'a>(pub(super) &'a TuiCopyModePrompt);

impl CopyModePromptRenderer<'_> {
    pub(super) fn draw(self, out: &mut String, cols: u16, rows: u16, theme: Theme) {
        if cols < 6 || rows == 0 {
            return;
        }
        let width = usize::from(cols);
        let p = theme.palette();
        let prefix = match self.0.kind {
            TuiCopyModePromptKind::SearchForward => "/",
            TuiCopyModePromptKind::SearchBackward => "?",
            TuiCopyModePromptKind::GotoLine => ":",
        };
        let clean = SanitizedTerminalText(&self.0.input).clean();
        let line = format!(
            "{}{}",
            theme.fg_bg_bold(p.gold, p.surface, prefix),
            theme.fg_bg(p.fg, p.surface, &format!("{clean}█"))
        );
        let row = theme.surface_row(&line, width);
        let _ = write!(out, "\x1b[{rows};1H{row}");
    }
}

pub(super) struct BufferPickerRenderer<'a> {
    pub(super) selected: usize,
    pub(super) buffers: &'a [PasteBufferRow],
}

impl BufferPickerRenderer<'_> {
    pub(super) fn draw(self, out: &mut String, ws: Rect, theme: Theme) {
        if ws.w < 10 || ws.h < 5 {
            return;
        }
        let max_w = ws.w.saturating_sub(2).max(8);
        let box_w = ws.w.saturating_sub(4).clamp(44, 72).min(max_w);
        let list_len = self.buffers.len().clamp(1, 10) as u16;
        let box_h = (list_len + 4).min(ws.h);
        let bx = ws.x + ws.w.saturating_sub(box_w) / 2;
        let by = ws.y + ws.h.saturating_sub(box_h) / 2;
        let inner = usize::from(box_w.saturating_sub(2));
        let p = theme.palette();
        let title = Theme::truncate_ellipsis(" Paste Buffers ", inner.saturating_sub(1));
        let fill = inner.saturating_sub(1 + Theme::display_width(&title));
        let _ = write!(
            out,
            "\x1b[{by};{bx}H{}{}{}",
            theme.fg_bg(p.primary, p.header, "╭─"),
            theme.fg_bg_bold(p.fg, p.header, &title),
            theme.fg_bg(p.primary, p.header, &format!("{}╮", "─".repeat(fill)))
        );
        let max_items = usize::from(box_h.saturating_sub(4)).max(1);
        let selected = self.selected.min(self.buffers.len().saturating_sub(1));
        let start = selected.saturating_sub(max_items / 2);
        let footer = theme.muted(" ↑↓ move · ↵ paste · d delete · esc close");
        for row_idx in 0..box_h.saturating_sub(2) {
            let y = by + 1 + row_idx;
            let content = if row_idx == box_h.saturating_sub(3) {
                theme.header_row(&footer, inner)
            } else if self.buffers.is_empty() && row_idx == 0 {
                theme.header_row(&theme.muted(" (no paste buffers)"), inner)
            } else if let Some(buf) = self.buffers.get(start + usize::from(row_idx)) {
                let is_sel = start + usize::from(row_idx) == selected;
                let cursor = if is_sel {
                    theme.primary("›")
                } else {
                    " ".into()
                };
                let name = if is_sel {
                    theme.bold(&buf.name)
                } else {
                    theme.text(&buf.name)
                };
                let size = theme.muted(&format!("{}B", buf.bytes));
                let clean = SanitizedTerminalText(&buf.preview).clean();
                let raw = format!(" {cursor} {name}  {size}  {}", theme.muted(&clean));
                if is_sel {
                    theme.surface_row(&raw, inner)
                } else {
                    theme.header_row(&raw, inner)
                }
            } else {
                theme.header_row("", inner)
            };
            let right_x = bx + box_w.saturating_sub(1);
            let _ = write!(
                out,
                "\x1b[{y};{bx}H{}{content}\x1b[{y};{right_x}H{}",
                theme.fg_bg(p.primary, p.header, "│"),
                theme.fg_bg(p.primary, p.header, "│")
            );
        }
        let bottom_y = by + box_h.saturating_sub(1);
        let _ = write!(
            out,
            "\x1b[{bottom_y};{bx}H{}",
            theme.fg_bg(p.primary, p.header, &format!("╰{}╯", "─".repeat(inner)))
        );
    }
}
