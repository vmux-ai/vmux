use bevy_ecs::prelude::MessageWriter;
use vmux_transport::ServiceRequest;

use crate::render::HitMap;
use crate::session::{PaneResizeDrag, SidebarResizeDrag, TuiDisplay, TuiModals};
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
                crate::navigator::NavigatorPointerInput::handle_scroll(
                    &mut nav,
                    if mouse.button == 64 { -1 } else { 1 },
                );
                None
            } else if mouse.pressed && mouse.button == 0 {
                crate::navigator::NavigatorPointerInput {
                    col: mouse.col,
                    row: mouse.row,
                }
                .handle_click(&mut nav, hits)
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
                crate::settings::SettingsPointerInput::handle_scroll(&mut modal, delta, &state);
                display.full_clear = true;
            } else if mouse.pressed && mouse.button == 0 {
                let ptr = crate::settings::SettingsPointerInput {
                    col: mouse.col,
                    row: mouse.row,
                };
                let (close, mutation) = ptr.handle_click(&mut modal, hits, &state);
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
