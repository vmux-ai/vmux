use std::fmt::Write as _;

use crate::theme::Theme;
use crate::world::PaneView;

use super::panes::PaneOverlay;
use super::{FrameRenderer, SanitizedTerminalText};

impl FrameRenderer<'_> {
    pub(super) fn draw_boxed_pane(out: &mut String, pane: &PaneView, theme: Theme) {
        if pane.rect.w == 0 || pane.rect.h == 0 {
            return;
        }
        if pane.rect.w < 3 || pane.rect.h < 2 {
            Self::draw_split_pane(out, pane, theme, false);
            return;
        }
        let p = theme.palette();
        let border = if pane.focused {
            p.primary
        } else {
            p.bg.lift(p.fg, 22)
        };
        let inner_w = usize::from(pane.rect.w.saturating_sub(2));
        let inner_h = pane.rect.h.saturating_sub(2);
        let paint_bg = theme.color;
        let clean_title = SanitizedTerminalText(&pane.title).clean();
        let title_plain = format!(
            " {} ",
            Theme::short_title(&clean_title, inner_w.saturating_sub(4))
        );
        let title = Theme::truncate_ellipsis(&title_plain, inner_w.saturating_sub(2));
        let title_styled = if pane.focused {
            theme.fg_bg_bold(p.fg, p.bg, &title)
        } else {
            theme.fg_bg(p.muted, p.bg, &title)
        };
        let fill = inner_w.saturating_sub(1 + Theme::display_width(&title));
        let _ = write!(
            out,
            "\x1b[{};{}H{}{title_styled}{}",
            pane.rect.y,
            pane.rect.x,
            theme.fg_bg(border, p.bg, "╭─"),
            theme.fg_bg(border, p.bg, &format!("{}╮", "─".repeat(fill)))
        );
        let overlay = PaneOverlay(pane);
        for row_idx in 0..inner_h {
            let y = pane.rect.y + 1 + row_idx;
            let sel = overlay.selection_cols(row_idx, inner_w);
            let content = match pane
                .viewport
                .as_ref()
                .and_then(|vp| Self::visible_line(vp, row_idx, inner_h, pane.scroll_top))
            {
                Some(line) => {
                    Self::render_term_line(line, inner_w, p, theme.color, paint_bg, false, sel)
                }
                None => Self::blank_term_line(inner_w, p, paint_bg),
            };
            let right_x = pane.rect.x + pane.rect.w.saturating_sub(1);
            let _ = write!(
                out,
                "\x1b[{y};{}H{}{content}\x1b[0m\x1b[{y};{right_x}H{}",
                pane.rect.x,
                theme.fg_bg(border, p.bg, "│"),
                theme.fg_bg(border, p.bg, "│")
            );
        }
        overlay.draw_scroll_badge(
            out,
            pane.rect.x + 1,
            pane.rect.y + 1,
            inner_w as u16,
            inner_h,
            theme,
        );
        let bottom_y = pane.rect.y + pane.rect.h.saturating_sub(1);
        let _ = write!(
            out,
            "\x1b[{bottom_y};{}H{}",
            pane.rect.x,
            theme.fg_bg(border, p.bg, &format!("╰{}╯", "─".repeat(inner_w)))
        );
    }

    pub(super) fn render_too_small(cols: u16, rows: u16, theme: Theme) -> String {
        let mut out = String::from("\x1b[?25l\x1b[0m");
        let w = usize::from(cols.max(1));
        let h = rows.max(1);
        let msg = format!(
            "Resize terminal ({cols}x{rows}; need {}x{})",
            super::layout::MIN_COLS,
            super::layout::MIN_ROWS
        );
        let mid = (h / 2).max(1);
        for y in 1..=h {
            let text = if y == mid { msg.as_str() } else { "" };
            let row = theme.panel_row(&theme.muted(text), w);
            let _ = write!(out, "\x1b[{y};1H{row}");
        }
        out
    }
}
