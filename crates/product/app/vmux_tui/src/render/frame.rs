#![cfg(test)]

use std::fmt::Write as _;

use bevy_ecs::prelude::Entity;
use vmux_setting::state::SettingsUiState;
use vmux_shell::state::LayoutUiState;

use crate::input::TuiCopyModePrompt;
use crate::navigator::{FileNavigator, NavigatorCanvas};
use crate::session::{
    CommandPromptModal, PaneDragTarget, PasteBufferPickerModal, SpacePickerModal,
};
use crate::settings::{SettingsCanvas, SettingsModal};
use crate::theme::{BarPosition, Palette, Theme, ThemePreset};
use crate::world::{Divider, FindWindowEntry, PaneView, Rect, TreeEntry};

use super::HitMap;
use super::bars::{LeaderOverlay, TabBarPainted};
use super::buffer_picker::{BufferPickerRenderer, CopyModePromptRenderer, PasteBufferRow};
use super::command_prompt::PromptLineFormat;
use super::dividers::DividersCanvas;
use super::layout::{FrameLayout, FrameRects, MIN_COLS, MIN_ROWS, TooSmallFrame};
use super::panes::PanesRendered;
use super::sidebar::SidebarCanvas;
use super::space_switcher::SpaceSwitcherCanvas;
use super::status_bar::StatusBarCanvas;
use super::tree_picker::{
    DrawDisplayPanesFn, DrawRenameTabFn, FindWindowCanvas, OverlayFrameCanvas, TreePickerCanvas,
};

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
            let rects: Vec<(Entity, Rect, bool)> =
                panes.iter().map(|v| (v.pane, v.rect, v.focused)).collect();
            DrawDisplayPanesFn::from(OverlayFrameCanvas { out, theme })(pane_ids, &rects);
        }
        if let Some((selected, entries)) = self.tree_picker.as_ref() {
            () = <()>::from(TreePickerCanvas {
                out,
                ws,
                theme,
                selected: *selected,
                entries,
            });
        }
        if let Some((query, selected, entries)) = self.find_window.as_ref() {
            () = <()>::from(FindWindowCanvas {
                out,
                ws,
                theme,
                query,
                selected: *selected,
                entries,
            });
        }
        if let Some(draft) = self.rename_tab.as_deref() {
            DrawRenameTabFn::from(OverlayFrameCanvas { out, theme })(ws, draft);
        }
    }
}

#[derive(Default)]
pub(crate) struct FrameOverlays<'a> {
    pub(crate) space_picker: Option<&'a SpacePickerModal>,
    pub(crate) command_prompt: Option<&'a CommandPromptModal>,
    pub(crate) copy_mode_prompt: Option<&'a TuiCopyModePrompt>,
    pub(crate) buffer_picker: Option<(&'a PasteBufferPickerModal, Vec<PasteBufferRow>)>,
    pub(crate) settings_modal: Option<(&'a SettingsModal, SettingsUiState)>,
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

    fn draw(
        &self,
        out: &mut String,
        (ws, cols, rows): (Rect, u16, u16),
        panes: &[PaneView],
        ui: &LayoutUiState,
        show_leader: bool,
        theme: Theme,
        hits: &mut HitMap,
    ) {
        if let Some(picker) = self.space_picker {
            () = <()>::from(SpaceSwitcherCanvas {
                out,
                theme,
                ws,
                ui,
                picker,
            });
        }
        self.power.draw(out, ws, panes, theme);
        if let Some((modal, settings_ui)) = &self.settings_modal {
            () = <()>::from(SettingsCanvas {
                out,
                theme,
                modal,
                ws,
                state: settings_ui,
                hits,
            });
        }
        if let Some(nav) = self.navigator {
            () = <()>::from(NavigatorCanvas {
                out,
                ws,
                theme,
                nav,
                hits,
            });
        }
        if let Some((picker, buffers)) = &self.buffer_picker {
            out.push_str(&String::from(BufferPickerRenderer {
                selected: picker.selected,
                buffers,
                ws,
                theme,
            }));
        }
        if let Some(prompt) = self.command_prompt {
            out.push_str(&String::from(PromptLineFormat {
                modal: prompt,
                cols,
                rows,
                theme,
            }));
        } else if let Some(prompt) = self.copy_mode_prompt {
            out.push_str(&String::from(CopyModePromptRenderer {
                prompt,
                cols,
                rows,
                theme,
            }));
        } else if show_leader {
            out.push_str(&String::from(LeaderOverlay { theme, cols, rows }));
        }
    }
}

pub(crate) struct FrameCanvas {
    pub(crate) cols: u16,
    pub(crate) rows: u16,
}

impl FrameCanvas {
    pub(crate) fn build(
        self,
        (ui, panes, dividers): (&LayoutUiState, &[PaneView], &[Divider]),
        (bar_position, sidebar_width, sidebar_dragging, dragged_panes): (
            BarPosition,
            Option<u16>,
            bool,
            &[PaneDragTarget],
        ),
        (theme_preset, palette, color): (ThemePreset, Option<Palette>, bool),
        (pane_gap, zoomed, leader): (bool, bool, bool),
        overlays: FrameOverlays<'_>,
    ) -> (String, HitMap) {
        let (cols, rows) = (self.cols, self.rows);
        let theme = palette.map_or_else(
            || Theme::from((theme_preset, color)),
            |p| Theme::from((theme_preset, p, color)),
        );
        let layout = FrameLayout { cols, rows };
        if layout.cols < MIN_COLS || layout.rows < MIN_ROWS {
            return (
                String::from(TooSmallFrame { layout, theme }),
                HitMap::default(),
            );
        }
        let (side_open, head_open) = ui
            .layout
            .map_or((true, true), |l| (l.side_sheet_open, l.header_open));
        let FrameRects(side_r, bar_r, ws) =
            FrameRects::from((layout, side_open, head_open, bar_position, sidebar_width));
        let mut out = String::with_capacity(usize::from(cols) * usize::from(rows) * 3);
        let mut hits = HitMap {
            dividers: dividers.to_vec(),
            ..HitMap::default()
        };
        out.push_str("\x1b[?2026h\x1b[?25l\x1b[0m");
        if let Some(side) = side_r {
            () = <()>::from(SidebarCanvas {
                out: &mut out,
                theme,
                rect: side,
                ui,
                dragging: sidebar_dragging,
                hits: &mut hits,
            });
        }
        if let Some(bar) = bar_r {
            let sync = overlays.power.synchronized;
            let _ = TabBarPainted::from((&mut out, theme, bar, ui, zoomed, sync, &mut hits));
            let sr = Rect {
                x: bar.x,
                y: rows.max(1),
                w: bar.w,
                h: 1,
            };
            () = <()>::from(StatusBarCanvas {
                out: &mut out,
                theme,
                rect: sr,
                ui,
                panes,
                leader,
                synchronized: sync,
            });
        }
        let PanesRendered(cursor_pos) =
            PanesRendered::from((&mut out, theme, panes, pane_gap, !overlays.has_any()));
        if !pane_gap {
            let foc = panes.iter().find(|p| p.focused).map(|p| p.rect);
            out.push_str(&String::from(DividersCanvas(
                ws,
                dividers,
                foc,
                dragged_panes,
                theme,
            )));
        }
        overlays.draw(
            &mut out,
            (ws, cols, rows),
            panes,
            ui,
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
