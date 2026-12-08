use std::fmt::Write as _;

use vmux_layout::state::LayoutUiState;
use vmux_setting::state::SettingsUiState;

use crate::navigator::{FileNavigator, NavigatorRenderer};
use crate::session::{CommandPromptModal, PaneDragTarget, SpacePickerModal};
use crate::settings::{SettingsModal, SettingsRenderer};
use crate::theme::{BarPosition, Palette, Theme, ThemePreset};
use crate::world::{Divider, PaneView, Rect};

use super::command_prompt::CommandPromptRenderer;
use super::{FrameRenderer, HitMap};

impl FrameRenderer<'_> {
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
        space_picker: Option<&SpacePickerModal>,
        command_prompt: Option<&CommandPromptModal>,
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
        let sidebar_open = ui.layout.map(|l| l.side_sheet_open).unwrap_or(true);
        let header_open = ui.layout.map(|l| l.header_open).unwrap_or(true);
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
        out.push_str("\x1b[?2026h\x1b[?25l\x1b[0m");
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
        let has_modal = space_picker.is_some()
            || command_prompt.is_some()
            || settings_modal.is_some()
            || navigator.is_some();
        let cursor_pos = Self::draw_panes(&mut out, panes, pane_gap, theme, !has_modal);
        if !pane_gap {
            let focused_rect = panes.iter().find(|p| p.focused).map(|p| p.rect);
            Self::draw_dividers(
                &mut out,
                workspace_rect,
                dividers,
                focused_rect,
                dragged_panes,
                theme,
            );
        }
        if let Some(picker) = space_picker {
            Self::draw_space_switcher(&mut out, workspace_rect, ui, picker, theme);
        }
        if let Some((modal, settings_ui)) = settings_modal {
            SettingsRenderer(modal).draw(&mut out, workspace_rect, settings_ui, theme, &mut hits);
        }
        if let Some(nav) = navigator {
            NavigatorRenderer(nav).draw(&mut out, workspace_rect, theme, &mut hits);
        }
        if let Some(prompt) = command_prompt {
            CommandPromptRenderer(prompt).draw(&mut out, cols, rows, theme);
        } else if tab_bar_rect.is_none() && leader {
            Self::draw_leader_overlay(&mut out, cols, rows, theme);
        }
        if let Some((cy, cx)) = cursor_pos {
            let _ = write!(out, "\x1b[{cy};{cx}H\x1b[?25h");
        }
        out.push_str("\x1b[?2026l");
        (out, hits)
    }
}
