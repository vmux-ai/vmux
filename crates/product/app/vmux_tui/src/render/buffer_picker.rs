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

impl From<(&str, &str)> for PasteBufferRow {
    fn from((name, content): (&str, &str)) -> Self {
        Self {
            name: name.to_string(),
            bytes: content.len(),
            preview: String::from(vmux_terminal::PasteBufferPreview(content, 48)),
        }
    }
}

pub(super) struct CopyModePromptRenderer<'a> {
    pub(super) prompt: &'a TuiCopyModePrompt,
    pub(super) cols: u16,
    pub(super) rows: u16,
    pub(super) theme: Theme,
}

impl From<CopyModePromptRenderer<'_>> for String {
    fn from(renderer: CopyModePromptRenderer<'_>) -> Self {
        if renderer.cols < 6 || renderer.rows == 0 {
            return Self::new();
        }
        let width = usize::from(renderer.cols);
        let p = renderer.theme.palette();
        let prefix = match renderer.prompt.kind {
            TuiCopyModePromptKind::SearchForward => "/",
            TuiCopyModePromptKind::SearchBackward => "?",
            TuiCopyModePromptKind::GotoLine => ":",
        };
        let clean = String::from(SanitizedTerminalText(&renderer.prompt.input));
        let line = format!(
            "{}{}",
            renderer.theme.fg_bg_bold(p.gold, p.surface, prefix),
            renderer.theme.fg_bg(p.fg, p.surface, &format!("{clean}█"))
        );
        let row = renderer.theme.surface_row(&line, width);
        format!("\x1b[{};1H{row}", renderer.rows)
    }
}

pub(super) struct BufferPickerRenderer<'a> {
    pub(super) selected: usize,
    pub(super) buffers: &'a [PasteBufferRow],
    pub(super) ws: Rect,
    pub(super) theme: Theme,
}

impl From<BufferPickerRenderer<'_>> for String {
    fn from(renderer: BufferPickerRenderer<'_>) -> Self {
        let ws = renderer.ws;
        let theme = renderer.theme;
        if ws.w < 10 || ws.h < 5 {
            return Self::new();
        }
        let mut out = Self::new();
        let max_w = ws.w.saturating_sub(2).max(8);
        let box_w = ws.w.saturating_sub(4).clamp(44, 72).min(max_w);
        let list_len = renderer.buffers.len().clamp(1, 10) as u16;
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
        let selected = renderer
            .selected
            .min(renderer.buffers.len().saturating_sub(1));
        let start = selected.saturating_sub(max_items / 2);
        let footer = theme.muted(" ↑↓ move · ↵ paste · d delete · esc close");
        for row_idx in 0..box_h.saturating_sub(2) {
            let y = by + 1 + row_idx;
            let content = if row_idx == box_h.saturating_sub(3) {
                theme.header_row(&footer, inner)
            } else if renderer.buffers.is_empty() && row_idx == 0 {
                theme.header_row(&theme.muted(" (no paste buffers)"), inner)
            } else if let Some(buf) = renderer.buffers.get(start + usize::from(row_idx)) {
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
                let clean = String::from(SanitizedTerminalText(&buf.preview));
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
        out
    }
}
