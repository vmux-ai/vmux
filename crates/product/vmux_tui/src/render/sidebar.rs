use std::fmt::Write as _;

use vmux_layout::state::LayoutUiState;

use crate::theme::Theme;
use crate::world::Rect;

use super::{HitMap, RenderedFrame};

impl RenderedFrame {
    pub(super) fn draw_sidebar(
        out: &mut String,
        rect: Rect,
        ui: &LayoutUiState,
        dragging: bool,
        theme: Theme,
        hits: &mut HitMap,
    ) {
        hits.sidebar_x_end = rect.x + rect.w.saturating_sub(1);
        let inner = usize::from(rect.w);
        let active_space = ui
            .side_sheet
            .as_ref()
            .and_then(|sheet| sheet.active_space.as_ref())
            .or_else(|| ui.spaces.spaces.iter().find(|space| space.is_active))
            .map(|space| space.name.as_str())
            .unwrap_or("vmux");
        let mut rows = Vec::new();
        hits.sidebar_space_header_row = Some(rect.y);
        rows.push(theme.surface_row(
            &format!(
                " {} {} {}",
                theme.primary("●"),
                theme.bold(active_space),
                theme.muted("▾")
            ),
            inner,
        ));
        Self::push_active_session(&mut rows, rect.y, ui, inner, theme, hits);
        Self::push_sidebar_panes(&mut rows, rect.y, ui, inner, theme, hits);
        let settings_row = rect.h.saturating_sub(1);
        let files_row = rect.h.saturating_sub(2);
        hits.sidebar_settings_row = Some(rect.y + settings_row);
        if rect.h >= 4 {
            hits.sidebar_files_row = Some(rect.y + files_row);
        }
        let files_label = format!(" ⌕ Files     {}", theme.muted("^be"));
        let settings_label = format!(" ⚙ Settings  {}", theme.muted("^b,"));
        let p = theme.palette();
        let edge_color = if dragging {
            p.gold
        } else {
            p.bg.lift(p.fg, 20)
        };
        let drag_edge = Some(theme.fg_bg(edge_color, p.header, "│"));
        for row_idx in 0..rect.h {
            let y = rect.y + row_idx;
            let raw = if row_idx == settings_row {
                settings_label.as_str()
            } else if rect.h >= 4 && row_idx == files_row {
                files_label.as_str()
            } else {
                rows.get(usize::from(row_idx))
                    .map(String::as_str)
                    .unwrap_or("")
            };
            let line = theme.panel_row(raw, inner);
            let _ = write!(out, "\x1b[{y};{}H{line}", rect.x);
            if let Some(edge) = &drag_edge {
                let _ = write!(out, "\x1b[{y};{}H{edge}", hits.sidebar_x_end);
            }
        }
    }

    fn push_active_session(
        rows: &mut Vec<String>,
        base_y: u16,
        ui: &LayoutUiState,
        inner: usize,
        theme: Theme,
        hits: &mut HitMap,
    ) {
        if let Some(session) = &ui.active_session {
            let title = if session
                .task
                .as_ref()
                .is_some_and(|task| !task.name.trim().is_empty())
            {
                session.task.as_ref().unwrap().name.as_str()
            } else if !session.page.title.trim().is_empty() {
                session.page.title.as_str()
            } else {
                session.page.url.as_str()
            };
            let fitted_title = Theme::short_title(title, inner.saturating_sub(3));
            rows.push(format!("  {}", theme.bold(&fitted_title)));
            if !session.page.url.is_empty() {
                let fitted_url = Theme::fit_title(&session.page.url, inner.saturating_sub(3));
                rows.push(format!("  {}", theme.muted(&fitted_url)));
            }
        }
        Self::push_sidebar_projects(rows, base_y, ui, inner, theme, hits);
    }
}
