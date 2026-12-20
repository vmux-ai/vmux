use std::fmt::Write as _;

use bevy::prelude::Entity;
use vmux_layout::state::LayoutUiState;
use vmux_setting::state::SettingsUiState;

use crate::navigator::{FileNavigator, NavigatorRenderer};
use crate::session::{CommandPromptModal, PaneDragTarget, SpacePickerModal};
use crate::settings::{SettingsModal, SettingsRenderer};
use crate::theme::{BarPosition, Palette, Theme, ThemePreset};
use crate::world::{Divider, FindWindowEntry, PaneView, Rect, TreeEntry};

use super::command_prompt::CommandPromptRenderer;
use super::tree_picker::{FindWindowCanvas, OverlayChromeCanvas, TreePickerCanvas};
use super::{FrameRenderer, HitMap};

#[derive(Default)]
pub(crate) struct FramePowerOverlays {
    pub synchronized: bool,
    pub display_panes: Option<Vec<Entity>>,
    pub tree_picker: Option<(usize, Vec<TreeEntry>)>,
    pub find_window: Option<(String, usize, Vec<FindWindowEntry>)>,
    pub rename_tab: Option<String>,
}

impl FramePowerOverlays {
    pub(super) fn has_modal(&self) -> bool {
        self.tree_picker.is_some() || self.find_window.is_some() || self.rename_tab.is_some()
    }

    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    pub(super) fn draw_overlays(
        &self,
        out: &mut String,
        ws: Rect,
        panes: &[PaneView],
        dims: (u16, u16),
        theme: Theme,
        modals: (
            Option<(&SettingsModal, &SettingsUiState)>,
            Option<&FileNavigator>,
            Option<&CommandPromptModal>,
        ),
        hits: &mut HitMap,
    ) {
        let (cols, rows) = dims;
        let (settings_modal, navigator, command_prompt) = modals;
        if let Some(pane_ids) = self.display_panes.as_deref() {
            OverlayChromeCanvas { out, theme }.draw_display_panes(pane_ids, panes);
        }
        if let Some((selected, entries)) = self.tree_picker.as_ref() {
            TreePickerCanvas { out, ws, theme }.draw(*selected, entries);
        }
        if let Some((query, selected, entries)) = self.find_window.as_ref() {
            FindWindowCanvas { out, ws, theme }.draw(query, *selected, entries);
        }
        if let Some(draft) = self.rename_tab.as_deref() {
            OverlayChromeCanvas { out, theme }.draw_rename_tab(ws, draft);
        }
        if let Some((modal, settings_ui)) = settings_modal {
            SettingsRenderer(modal).draw(out, ws, settings_ui, theme, hits);
        }
        if let Some(nav) = navigator {
            NavigatorRenderer(nav).draw(out, ws, theme, hits);
        }
        if let Some(prompt) = command_prompt {
            CommandPromptRenderer(prompt).draw(out, cols, rows, theme);
        }
    }
}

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
        power: &FramePowerOverlays,
    ) -> (String, HitMap) {
        let theme = palette.map_or_else(
            || Theme::new(theme_preset, color),
            |p| Theme::with_palette(theme_preset, p, color),
        );
        if Self::is_too_small(cols, rows) {
            return (Self::render_too_small(cols, rows, theme), HitMap::default());
        }
        let (side_open, head_open) = ui
            .layout
            .map_or((true, true), |l| (l.side_sheet_open, l.header_open));
        let (side_r, bar_r, ws) = Self::layout_rects(
            cols,
            rows,
            side_open,
            head_open,
            bar_position,
            sidebar_width,
        );
        let mut out = String::with_capacity(usize::from(cols) * usize::from(rows) * 3);
        let mut hits = HitMap {
            dividers: dividers.to_vec(),
            ..HitMap::default()
        };
        out.push_str("\x1b[?2026h\x1b[?25l\x1b[0m");
        if let Some(side) = side_r {
            Self::draw_sidebar(&mut out, side, ui, sidebar_dragging, theme, &mut hits);
        }
        if let Some(bar) = bar_r {
            let sync = power.synchronized;
            Self::draw_tab_bar(&mut out, bar, ui, zoomed, sync, theme, &mut hits);
            let sr = Rect {
                x: bar.x,
                y: rows.max(1),
                w: bar.w,
                h: 1,
            };
            Self::draw_status_bar(&mut out, sr, ui, panes, leader, sync, theme);
        }
        let modals = (settings_modal, navigator, command_prompt);
        let has_modal = space_picker.is_some()
            || command_prompt.is_some()
            || settings_modal.is_some()
            || navigator.is_some()
            || power.has_modal();
        let cursor_pos = Self::draw_panes(&mut out, panes, pane_gap, theme, !has_modal);
        if !pane_gap {
            let foc = panes.iter().find(|p| p.focused).map(|p| p.rect);
            Self::draw_dividers(&mut out, ws, dividers, foc, dragged_panes, theme);
        }
        if let Some(picker) = space_picker {
            Self::draw_space_switcher(&mut out, ws, ui, picker, theme);
        }
        power.draw_overlays(&mut out, ws, panes, (cols, rows), theme, modals, &mut hits);
        if command_prompt.is_none() && bar_r.is_none() && leader {
            Self::draw_leader_overlay(&mut out, cols, rows, theme);
        }
        if let Some((cy, cx)) = cursor_pos {
            let _ = write!(out, "\x1b[{cy};{cx}H\x1b[?25h");
        }
        out.push_str("\x1b[?2026l");
        (out, hits)
    }
}
