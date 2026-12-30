use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_window::PrimaryWindow;
use vmux_ecs::{Order, UiState};
use vmux_setting::Settings;
use vmux_setting::state::SettingsUiState;
use vmux_terminal::{PasteBuffer, PasteBufferContent};

use crate::navigator::{FileNavigator, NavigatorCanvas};
use crate::session::{FindWindowModal, PasteBufferPickerModal, RenameTabModal, TreePickerModal};
use crate::settings::{SettingsCanvas, SettingsModal};
use crate::world::{
    FindWindowEntry, PaneRect, PowerOverlayState, Rect, TreeEntry, WorkspaceTreeQuery,
    WorkspaceWindowQuery,
};

use super::buffer_picker::{BufferPickerRenderer, PasteBufferRow};
use super::tree_picker::{
    DrawDisplayPanesFn, DrawRenameTabFn, FindWindowCanvas, OverlayFrameCanvas, TreePickerCanvas,
};
use super::{FramePass, HitMap, TuiRenderSet};

pub(super) struct RenderOverlaysPlugin;

impl Plugin for RenderOverlaysPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Last,
            (compose_power, compose_modals)
                .chain()
                .in_set(TuiRenderSet::Overlays),
        );
    }
}

fn compose_power(
    mut windows: Query<&mut FramePass, With<PrimaryWindow>>,
    state: PowerOverlayState,
    pane_rects: Query<(Entity, &PaneRect)>,
    tree_pickers: Query<&TreePickerModal>,
    find_windows: Query<&FindWindowModal>,
    rename_tabs: Query<&RenameTabModal>,
) {
    let Ok(mut pass) = windows.single_mut() else {
        return;
    };
    if !pass.active || pass.too_small {
        return;
    }
    let Some(theme) = pass.theme else {
        return;
    };
    let ws = pass.ws;
    if let Some(pane_ids) = state.active_display_panes() {
        let rects: Vec<(Entity, Rect, bool)> = pane_rects
            .iter()
            .map(|(entity, pane)| (entity, pane.rect, pane.focused))
            .collect();
        DrawDisplayPanesFn::from(OverlayFrameCanvas {
            out: &mut pass.content,
            theme,
        })(&pane_ids, &rects);
    }
    if let Some(modal) = tree_pickers.iter().next() {
        let entries = Vec::<TreeEntry>::from(WorkspaceTreeQuery(&state, &modal.collapsed));
        () = <()>::from(TreePickerCanvas {
            out: &mut pass.content,
            ws,
            theme,
            selected: modal.selected,
            entries: &entries,
        });
        pass.has_overlay = true;
    }
    if let Some(modal) = find_windows.iter().next() {
        let entries =
            Vec::<FindWindowEntry>::from(WorkspaceWindowQuery(&state, modal.query.as_str()));
        () = <()>::from(FindWindowCanvas {
            out: &mut pass.content,
            ws,
            theme,
            query: &modal.query,
            selected: modal.selected,
            entries: &entries,
        });
        pass.has_overlay = true;
    }
    if let Some(modal) = rename_tabs.iter().next() {
        DrawRenameTabFn::from(OverlayFrameCanvas {
            out: &mut pass.content,
            theme,
        })(ws, &modal.draft);
        pass.has_overlay = true;
    }
}

fn compose_modals(
    mut windows: Query<(&mut HitMap, &mut FramePass), With<PrimaryWindow>>,
    settings_modals: Query<&SettingsModal>,
    settings_states: Query<&UiState<SettingsUiState>, With<Settings>>,
    navigators: Query<&FileNavigator>,
    buffer_pickers: Query<&PasteBufferPickerModal>,
    paste_buffers: Query<(&Name, &Order, &PasteBufferContent), With<PasteBuffer>>,
) {
    let Ok((mut hits, mut pass)) = windows.single_mut() else {
        return;
    };
    if !pass.active || pass.too_small {
        return;
    }
    let Some(theme) = pass.theme else {
        return;
    };
    let ws = pass.ws;
    if let Some(modal) = settings_modals.iter().next()
        && let Some(settings_ui) = settings_states.iter().find_map(|s| s.retained.as_ref())
    {
        () = <()>::from(SettingsCanvas {
            out: &mut pass.content,
            theme,
            modal,
            ws,
            state: settings_ui,
            hits: &mut hits,
        });
        pass.has_overlay = true;
    }
    if let Some(nav) = navigators.iter().next() {
        () = <()>::from(NavigatorCanvas {
            out: &mut pass.content,
            ws,
            theme,
            nav,
            hits: &mut hits,
        });
        pass.has_overlay = true;
    }
    if let Some(picker) = buffer_pickers.iter().next() {
        let mut ordered: Vec<(u32, &str, &str)> = paste_buffers
            .iter()
            .map(|(name, order, content)| (order.0, name.as_str(), content.0.as_str()))
            .collect();
        ordered.sort_by_key(|(order, _, _)| *order);
        let rows: Vec<PasteBufferRow> = ordered
            .into_iter()
            .map(|(_, name, content)| PasteBufferRow::from((name, content)))
            .collect();
        pass.content.push_str(&String::from(BufferPickerRenderer {
            selected: picker.selected,
            buffers: &rows,
            ws,
            theme,
        }));
        pass.has_overlay = true;
    }
}
