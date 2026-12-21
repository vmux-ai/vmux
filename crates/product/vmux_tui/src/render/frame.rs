use std::fmt::Write as _;

use bevy::prelude::Entity;
use vmux_layout::state::LayoutUiState;
use vmux_setting::state::SettingsUiState;

use crate::input::TuiCopyModePrompt;
use crate::navigator::{FileNavigator, NavigatorRenderer};
use crate::session::{
    CommandPromptModal, PaneDragTarget, PasteBufferPickerModal, SpacePickerModal,
};
use crate::settings::{SettingsModal, SettingsRenderer};
use crate::theme::{BarPosition, Palette, Theme, ThemePreset};
use crate::world::{Divider, FindWindowEntry, PaneView, Rect, TreeEntry};

use super::buffer_picker::{BufferPickerRenderer, CopyModePromptRenderer, PasteBufferRow};
use super::command_prompt::CommandPromptRenderer;
use super::tree_picker::{FindWindowCanvas, OverlayFrameCanvas, TreePickerCanvas};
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

    pub(super) fn draw(&self, out: &mut String, ws: Rect, panes: &[PaneView], theme: Theme) {
        if let Some(pane_ids) = self.display_panes.as_deref() {
            OverlayFrameCanvas { out, theme }.draw_display_panes(pane_ids, panes);
        }
        if let Some((selected, entries)) = self.tree_picker.as_ref() {
            TreePickerCanvas { out, ws, theme }.draw(*selected, entries);
        }
        if let Some((query, selected, entries)) = self.find_window.as_ref() {
            FindWindowCanvas { out, ws, theme }.draw(query, *selected, entries);
        }
        if let Some(draft) = self.rename_tab.as_deref() {
            OverlayFrameCanvas { out, theme }.draw_rename_tab(ws, draft);
        }
    }
}

#[derive(Default)]
pub(crate) struct FrameOverlays<'a> {
    pub(crate) space_picker: Option<&'a SpacePickerModal>,
    pub(crate) command_prompt: Option<&'a CommandPromptModal>,
    pub(crate) copy_mode_prompt: Option<&'a TuiCopyModePrompt>,
    pub(crate) buffer_picker: Option<(&'a PasteBufferPickerModal, &'a [PasteBufferRow])>,
    pub(crate) settings_modal: Option<(&'a SettingsModal, &'a SettingsUiState)>,
    pub(crate) navigator: Option<&'a FileNavigator>,
    pub(crate) power: FramePowerOverlays,
}

impl FrameOverlays<'_> {
    fn has_any(&self) -> bool {
        self.space_picker.is_some()
            || self.command_prompt.is_some()
            || self.copy_mode_prompt.is_some()
            || self.buffer_picker.is_some()
            || self.settings_modal.is_some()
            || self.navigator.is_some()
            || self.power.has_modal()
    }

    #[allow(clippy::too_many_arguments)]
    fn draw(
        &self,
        out: &mut String,
        ws: Rect,
        panes: &[PaneView],
        ui: &LayoutUiState,
        cols: u16,
        rows: u16,
        show_leader: bool,
        theme: Theme,
        hits: &mut HitMap,
    ) {
        if let Some(picker) = self.space_picker {
            FrameRenderer::draw_space_switcher(out, ws, ui, picker, theme);
        }
        self.power.draw(out, ws, panes, theme);
        if let Some((modal, settings_ui)) = self.settings_modal {
            SettingsRenderer(modal).draw(out, ws, settings_ui, theme, hits);
        }
        if let Some(nav) = self.navigator {
            NavigatorRenderer(nav).draw(out, ws, theme, hits);
        }
        if let Some((picker, buffers)) = self.buffer_picker {
            BufferPickerRenderer {
                selected: picker.selected,
                buffers,
            }
            .draw(out, ws, theme);
        }
        if let Some(prompt) = self.command_prompt {
            CommandPromptRenderer(prompt).draw(out, cols, rows, theme);
        } else if let Some(prompt) = self.copy_mode_prompt {
            CopyModePromptRenderer(prompt).draw(out, cols, rows, theme);
        } else if show_leader {
            FrameRenderer::draw_leader_overlay(out, cols, rows, theme);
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
        overlays: FrameOverlays<'_>,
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
            let sync = overlays.power.synchronized;
            Self::draw_tab_bar(&mut out, bar, ui, zoomed, sync, theme, &mut hits);
            let sr = Rect {
                x: bar.x,
                y: rows.max(1),
                w: bar.w,
                h: 1,
            };
            Self::draw_status_bar(&mut out, sr, ui, panes, leader, sync, theme);
        }
        let cursor_pos = Self::draw_panes(&mut out, panes, pane_gap, theme, !overlays.has_any());
        if !pane_gap {
            let foc = panes.iter().find(|p| p.focused).map(|p| p.rect);
            Self::draw_dividers(&mut out, ws, dividers, foc, dragged_panes, theme);
        }
        overlays.draw(
            &mut out,
            ws,
            panes,
            ui,
            cols,
            rows,
            bar_r.is_none() && leader,
            theme,
            &mut hits,
        );
        if let Some((cy, cx)) = cursor_pos {
            let _ = write!(out, "\x1b[{cy};{cx}H\x1b[?25h");
        }
        out.push_str("\x1b[?2026l");
        (out, hits)
    }
}
