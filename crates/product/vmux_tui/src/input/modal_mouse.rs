use bevy::prelude::MessageWriter;
use vmux_ecs::service::ServiceRequest;

use crate::render::HitMap;
use crate::session::{PaneResizeDrag, SidebarResizeDrag, TuiDisplay, TuiModals};
use crate::world::{BootConfig, LayoutProjection};

use super::MouseEvent;

impl TuiModals<'_, '_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn handle_modal_mouse(
        &mut self,
        mouse: &MouseEvent,
        display: &mut TuiDisplay,
        hits: &HitMap,
        sidebar_drag: &mut SidebarResizeDrag,
        pane_drag: &mut PaneResizeDrag,
        boot: &BootConfig,
        projection: &LayoutProjection,
        service_requests: &mut MessageWriter<ServiceRequest>,
    ) -> bool {
        if !self.command_prompts.is_empty() {
            sidebar_drag.active = None;
            pane_drag.targets.clear();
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
        if !self.settings_modals.modals.is_empty() {
            let state = self.settings_state();
            sidebar_drag.active = None;
            pane_drag.targets.clear();
            if mouse.button == 64 || mouse.button == 65 {
                let delta = if mouse.button == 64 { -1 } else { 1 };
                self.settings_modals.handle_scroll(delta, &state);
                display.full_clear = true;
            } else if mouse.pressed
                && mouse.button == 0
                && let Some((modal_entity, close, mutation)) = self
                    .settings_modals
                    .handle_click(mouse.col, mouse.row, hits, &state)
            {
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
            sidebar_drag.active = None;
            pane_drag.targets.clear();
            return true;
        }
        false
    }
}
