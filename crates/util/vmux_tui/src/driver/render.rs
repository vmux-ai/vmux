use std::fmt::Write as _;
use std::time::Instant;

use vmux_api::terminal::TermColor;
use vmux_layout::state::LayoutUiState;
use vmux_setting::state::SettingsUiState;

use crate::navigator::FileNavigator;
use crate::render::{HitMap, RenderedFrame};
use crate::session::{PaneDragTarget, TuiDisplay};
use crate::settings::SettingsModal;
use crate::theme::{BarPosition, Palette, Rgb, Theme, ThemePreset};
use crate::world::{Divider, PaneView, Rect};

mod panes;
mod projection;
mod shell;

impl RenderedFrame {
    const MIN_COLS: u16 = 20;
    const MIN_ROWS: u16 = 6;
    pub(crate) const SIDEBAR_MIN_WIDTH: u16 = 16;

    pub(crate) fn is_too_small(cols: u16, rows: u16) -> bool {
        cols < Self::MIN_COLS || rows < Self::MIN_ROWS
    }

    pub(crate) fn clamp_sidebar_width(cols: u16, requested: u16) -> u16 {
        let max_w = (cols / 2).max(20).min(cols.saturating_sub(Self::MIN_COLS));
        let min_w = Self::SIDEBAR_MIN_WIDTH.min(max_w);
        requested.clamp(min_w, max_w)
    }

    pub(crate) fn layout_rects(
        cols: u16,
        rows: u16,
        sidebar_open: bool,
        header_open: bool,
        bar_position: BarPosition,
        sidebar_width: Option<u16>,
    ) -> (Option<Rect>, Option<Rect>, Rect) {
        let width = cols.max(1);
        let height = rows.max(1);
        let show_sidebar = sidebar_open && width >= 78;
        let side_w = if show_sidebar {
            match sidebar_width {
                Some(requested) => Self::clamp_sidebar_width(width, requested),
                None => ((u32::from(width) * 20) / 100).clamp(20, 28) as u16,
            }
        } else {
            0
        };
        let sidebar = show_sidebar.then_some(Rect {
            x: 1,
            y: 1,
            w: side_w,
            h: height,
        });
        let main_x = if show_sidebar { side_w + 1 } else { 1 };
        let main_w = width.saturating_sub(main_x.saturating_sub(1)).max(1);
        if !header_open || height < 3 {
            let workspace = Rect {
                x: main_x,
                y: 1,
                w: main_w,
                h: height,
            };
            return (sidebar, None, workspace);
        }
        let (tab_y, ws_y) = match bar_position {
            BarPosition::Top => (1, 2),
            BarPosition::Bottom => (height.saturating_sub(1).max(2), 1),
        };
        let bar = Rect {
            x: main_x,
            y: tab_y,
            w: main_w,
            h: 1,
        };
        let workspace = Rect {
            x: main_x,
            y: ws_y,
            w: main_w,
            h: height.saturating_sub(2).max(1),
        };
        (sidebar, Some(bar), workspace)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn build(
        ui: &LayoutUiState,
        panes: &[PaneView],
        dividers: &[Divider],
        bar_position: BarPosition,
        sidebar_width: Option<u16>,
        sidebar_dragging: bool,
        dragged_panes: &[PaneDragTarget],
        theme_preset: ThemePreset,
        palette: Option<Palette>,
        pane_gap: bool,
        zoomed: bool,
        color: bool,
        cols: u16,
        rows: u16,
        leader: bool,
        space_picker: Option<usize>,
        settings_modal: Option<(&SettingsModal, &SettingsUiState)>,
        navigator: Option<&FileNavigator>,
    ) -> (String, HitMap) {
        let theme = match palette {
            Some(palette) => Theme::with_palette(theme_preset, palette, color),
            None => Theme::new(theme_preset, color),
        };
        if Self::is_too_small(cols, rows) {
            return (Self::render_too_small(cols, rows, theme), HitMap::default());
        }
        let sidebar_open = ui
            .layout
            .map(|layout| layout.side_sheet_open)
            .unwrap_or(true);
        let header_open = ui.layout.map(|layout| layout.header_open).unwrap_or(true);
        let (sidebar_rect, tab_bar_rect, workspace_rect) = Self::layout_rects(
            cols,
            rows,
            sidebar_open,
            header_open,
            bar_position,
            sidebar_width,
        );
        let mut out = String::with_capacity(usize::from(cols) * usize::from(rows) * 3);
        let mut hits = HitMap {
            dividers: dividers.to_vec(),
            ..HitMap::default()
        };
        out.push_str("\x1b[?25l\x1b[0m");
        if let Some(side) = sidebar_rect {
            Self::draw_sidebar(&mut out, side, ui, sidebar_dragging, theme, &mut hits);
        }
        if let Some(bar) = tab_bar_rect {
            Self::draw_tab_bar(&mut out, bar, ui, zoomed, theme, &mut hits);
            let status_rect = Rect {
                x: bar.x,
                y: rows.max(1),
                w: bar.w,
                h: 1,
            };
            Self::draw_status_bar(&mut out, status_rect, ui, panes, leader, theme);
        }
        let focused_rect = panes.iter().find(|p| p.focused).map(|p| p.rect);
        let dim_unfocused = !pane_gap && panes.len() > 1;
        let mut cursor_pos = None;
        for pane in panes {
            if pane_gap {
                Self::draw_boxed_pane(&mut out, pane, theme);
            } else {
                Self::draw_split_pane(&mut out, pane, theme, dim_unfocused && !pane.focused);
            }
            if pane.focused
                && space_picker.is_none()
                && settings_modal.is_none()
                && navigator.is_none()
                && pane.scroll_top.is_none()
                && let Some(viewport) = &pane.viewport
            {
                cursor_pos = Self::cursor_coords(pane.rect, viewport, pane_gap);
            }
        }
        if !pane_gap {
            Self::draw_dividers(
                &mut out,
                workspace_rect,
                dividers,
                focused_rect,
                dragged_panes,
                theme,
            );
        }
        if let Some(selected) = space_picker {
            Self::draw_space_switcher(&mut out, workspace_rect, ui, selected, theme);
        }
        if let Some((modal, settings_ui)) = settings_modal {
            modal.draw(&mut out, workspace_rect, settings_ui, theme, &mut hits);
        }
        if let Some(nav) = navigator {
            nav.draw(&mut out, workspace_rect, theme, &mut hits);
        }
        if tab_bar_rect.is_none() && leader {
            Self::draw_leader_overlay(&mut out, cols, rows, theme);
        }
        if let Some((cy, cx)) = cursor_pos {
            let _ = write!(out, "\x1b[{cy};{cx}H\x1b[?25h");
        }
        (out, hits)
    }

    fn render_too_small(cols: u16, rows: u16, theme: Theme) -> String {
        let mut out = String::from("\x1b[?25l\x1b[0m");
        let w = usize::from(cols.max(1));
        let h = rows.max(1);
        let msg = format!(
            "Resize terminal ({cols}x{rows}; need {}x{})",
            Self::MIN_COLS,
            Self::MIN_ROWS
        );
        let mid = (h / 2).max(1);
        for y in 1..=h {
            let text = if y == mid { msg.as_str() } else { "" };
            let row = theme.panel_row(&theme.muted(text), w);
            let _ = write!(out, "\x1b[{y};1H{row}");
        }
        out
    }

    pub(crate) fn commit(&mut self, display: &mut TuiDisplay, frame: String) {
        display.last_render = Instant::now();
        if !display.full_clear && frame == self.content {
            self.pending_flush = false;
            return;
        }
        self.full_clear = display.full_clear;
        display.full_clear = false;
        self.content = frame;
        self.pending_flush = true;
    }

    fn resolve_color(color: &TermColor, palette: Palette) -> Option<Rgb> {
        match *color {
            TermColor::Default => None,
            TermColor::Indexed(index) => Some(palette.ansi(index)),
            TermColor::Rgb(r, g, b) => Some(Rgb(r, g, b)),
        }
    }
}
