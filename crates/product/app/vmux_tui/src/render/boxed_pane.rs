use std::fmt::Write as _;

use crate::theme::{AnsiFgBg, AnsiFgBgBold, DisplayWidth, Rgb, ShortTitle, Theme, TruncatedText};
use crate::world::PaneView;

use super::SanitizedTerminalText;
use super::panes::{
    PaneScrollBadge, PaneSelectionCols, PanesRendered, SplitPaneDraw, VisibleTermLine,
};
use super::term_line::{BlankTermLine, TermLinePainter};

pub(super) struct BoxedPaneCanvas<'a> {
    pub(super) out: &'a mut String,
    pub(super) theme: Theme,
    pub(super) pane: &'a PaneView,
}

impl From<BoxedPaneCanvas<'_>> for PanesRendered {
    fn from(canvas: BoxedPaneCanvas<'_>) -> Self {
        let BoxedPaneCanvas { out, theme, pane } = canvas;
        if pane.rect.w == 0 || pane.rect.h == 0 {
            return Self(None);
        }
        if pane.rect.w < 3 || pane.rect.h < 2 {
            out.push_str(&String::from(SplitPaneDraw {
                pane,
                theme,
                dimmed: false,
            }));
            return Self(None);
        }
        let p = theme.palette;
        let border = if pane.focused {
            p.primary
        } else {
            Rgb::from((p.bg, p.fg, 22, 100))
        };
        let inner_w = usize::from(pane.rect.w.saturating_sub(2));
        let inner_h = pane.rect.h.saturating_sub(2);
        let paint_bg = theme.color;
        let clean_title = String::from(SanitizedTerminalText(&pane.title));
        let title_plain = format!(
            " {} ",
            String::from(ShortTitle(&clean_title, inner_w.saturating_sub(4)))
        );
        let title = String::from(TruncatedText(&title_plain, inner_w.saturating_sub(2)));
        let fg = |c, s: &str| String::from(AnsiFgBg(theme, c, p.bg, s));
        let title_styled = if pane.focused {
            String::from(AnsiFgBgBold(theme, p.fg, p.bg, &title))
        } else {
            fg(p.muted, &title)
        };
        let fill = inner_w.saturating_sub(1 + DisplayWidth::from(&title).0);
        let top_right = format!("{}╮", "─".repeat(fill));
        let _ = write!(
            out,
            "\x1b[{};{}H{}{title_styled}{}",
            pane.rect.y,
            pane.rect.x,
            fg(border, "╭─"),
            fg(border, &top_right)
        );
        let edge = fg(border, "│");
        for row_idx in 0..inner_h {
            let y = pane.rect.y + 1 + row_idx;
            let sel = PaneSelectionCols::from((pane, row_idx, inner_w)).0;
            let content = match pane
                .viewport
                .as_ref()
                .and_then(|vp| VisibleTermLine::from((vp, row_idx, inner_h, pane.scroll_top)).0)
            {
                Some(line) => String::from(TermLinePainter {
                    palette: p,
                    color: theme.color,
                    paint_bg,
                    dimmed: false,
                    selection: sel,
                    line,
                    max_cols: inner_w,
                }),
                None => String::from(BlankTermLine {
                    cols: inner_w,
                    palette: p,
                    paint_bg,
                }),
            };
            let right_x = pane.rect.x + pane.rect.w.saturating_sub(1);
            let _ = write!(
                out,
                "\x1b[{y};{}H{edge}{content}\x1b[0m\x1b[{y};{right_x}H{edge}",
                pane.rect.x
            );
        }
        out.push_str(&String::from(PaneScrollBadge {
            pane,
            inner_x: pane.rect.x + 1,
            inner_y: pane.rect.y + 1,
            inner_w: inner_w as u16,
            inner_h,
            theme,
        }));
        let bottom_y = pane.rect.y + pane.rect.h.saturating_sub(1);
        let bottom = format!("╰{}╯", "─".repeat(inner_w));
        let _ = write!(
            out,
            "\x1b[{bottom_y};{}H{}",
            pane.rect.x,
            fg(border, &bottom)
        );
        Self(None)
    }
}
