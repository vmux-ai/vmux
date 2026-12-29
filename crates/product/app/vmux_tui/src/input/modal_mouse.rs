use bevy_ecs::prelude::MessageWriter;
use vmux_transport::ServiceRequest;

use crate::navigator::{NavigatorAction, NavigatorNavigation, NavigatorPointerInput};
use crate::render::HitMap;
use crate::session::{PaneResizeDrag, SidebarResizeDrag, TuiDisplay, TuiModals};
use crate::settings::SettingsPointerInput;
use crate::world::{BootConfig, LayoutProjection};

use super::MouseEvent;

impl TuiModals<'_, '_> {
    pub(super) fn handle_modal_mouse(
        &mut self,
        mouse: &MouseEvent,
        display: &mut TuiDisplay,
        hits: &HitMap,
        (sidebar_drag, pane_drag): (&mut SidebarResizeDrag, &mut PaneResizeDrag),
        boot: &BootConfig,
        projection: &LayoutProjection,
        service_requests: &mut MessageWriter<ServiceRequest>,
    ) -> bool {
        if !self.command_prompts.is_empty() {
            (sidebar_drag.active, pane_drag.targets) = (None, Vec::new());
            return true;
        }
        if let Ok((nav_entity, mut nav)) = self.navigators.single_mut() {
            sidebar_drag.active = None;
            pane_drag.targets.clear();
            let chosen = if mouse.button == 64 || mouse.button == 65 {
                let delta = if mouse.button == 64 { -3 } else { 3 };
                let _ = NavigatorAction::try_from(NavigatorNavigation(&mut nav, delta, None));
                None
            } else if mouse.pressed && mouse.button == 0 {
                let ptr = NavigatorPointerInput(mouse.col, mouse.row);
                NavigatorAction::try_from((ptr, &mut *nav, hits)).ok()
            } else {
                None
            };
            if let Some(action) = chosen {
                self.apply_navigator_action(
                    nav_entity,
                    action,
                    display,
                    projection,
                    service_requests,
                );
            }
            display.full_clear = true;
            return true;
        }
        if let Some(state) = (!self.settings_modals.is_empty()).then(|| self.settings_state())
            && let Ok((modal_entity, mut modal)) = self.settings_modals.single_mut()
        {
            (sidebar_drag.active, pane_drag.targets) = (None, Vec::new());
            if mouse.button == 64 || mouse.button == 65 {
                let delta = if mouse.button == 64 { -1 } else { 1 };
                let mut ptr = SettingsPointerInput(0, 0, delta, &mut modal, hits, &state);
                () = <()>::from(&mut ptr);
                display.full_clear = true;
            } else if mouse.pressed && mouse.button == 0 {
                let ptr = SettingsPointerInput(mouse.col, mouse.row, 0, &mut modal, hits, &state);
                let (close, mutation) = ptr.into();
                if let Some(mutation) = mutation {
                    self.apply_settings_mutation(mutation, display, boot, projection);
                }
                if close {
                    self.commands.entity(modal_entity).try_despawn();
                    display.modal_closed = true;
                }
                display.full_clear = true;
            }
            return true;
        }
        if !self.space_pickers.is_empty() {
            (sidebar_drag.active, pane_drag.targets) = (None, Vec::new());
            return true;
        }
        false
    }
}
