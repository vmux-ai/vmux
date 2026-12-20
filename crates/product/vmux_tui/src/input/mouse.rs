use bevy::prelude::MessageWriter;
use vmux_api::protocol::ClientMessage;
use vmux_ecs::service::ServiceRequest;
use vmux_layout::SelectRequest;
use vmux_layout::settings::LayoutSettings;

use crate::render::HitMap;
use crate::session::{PaneResizeDrag, PaneWeightResize, SidebarResizeDrag, TuiDisplay, TuiModals};
use crate::world::{BootConfig, LayoutProjection, TerminalProcessLookup};

use super::MouseEvent;

impl TuiModals<'_, '_> {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn handle_mouse(
        &mut self,
        mouse: &MouseEvent,
        display: &mut TuiDisplay,
        hits: &HitMap,
        sidebar_drag: &mut SidebarResizeDrag,
        pane_drag: &mut PaneResizeDrag,
        boot: &BootConfig,
        layout_settings: &LayoutSettings,
        projection: &LayoutProjection,
        select_requests: &mut MessageWriter<SelectRequest>,
        service_requests: &mut MessageWriter<ServiceRequest>,
        pane_resizes: &mut MessageWriter<PaneWeightResize>,
    ) {
        if self.handle_modal_mouse(
            mouse,
            display,
            hits,
            sidebar_drag,
            pane_drag,
            boot,
            projection,
            service_requests,
        ) {
            return;
        }
        if (sidebar_drag.active.is_some() || !pane_drag.targets.is_empty())
            && self.handle_active_drag(
                mouse,
                display,
                sidebar_drag,
                pane_drag,
                boot,
                projection,
                pane_resizes,
            )
        {
            return;
        }
        if mouse.button == 64 || mouse.button == 65 {
            let pane_gap = layout_settings.pane.gap > 0.0;
            if let Some((_, pane)) = self.pane_at(mouse.col, mouse.row)
                && let Some(terminal) = pane.terminal
            {
                let lookup = TerminalProcessLookup(projection);
                if lookup.forwards_mouse_wheel(terminal)
                    && let Some(process_id) = lookup.process_id(terminal)
                {
                    let inset = u16::from(pane_gap);
                    let col = mouse.col.saturating_sub(pane.rect.x.saturating_add(inset));
                    let row = mouse.row.saturating_sub(pane.rect.y.saturating_add(inset));
                    self.clear_terminal_scroll(terminal, projection);
                    service_requests.write(ServiceRequest(ClientMessage::MouseWheel {
                        process_id,
                        up: mouse.button == 64,
                        col,
                        row,
                        modifiers: 0,
                    }));
                } else {
                    let delta = if mouse.button == 64 { -3 } else { 3 };
                    let pane_rows = pane.rect.pty_size(pane_gap).1;
                    self.scroll_terminal(terminal, delta, pane_rows, projection);
                }
            }
            return;
        }
        if mouse.button & 32 != 0 {
            if display.focus_follows_mouse
                && (mouse.button & 3) == 3
                && let Some((entity, pane)) = self.pane_at(mouse.col, mouse.row)
                && !pane.focused
            {
                self.select_pane(entity, None, projection, select_requests);
            }
            return;
        }
        if mouse.pressed && mouse.button == 0 {
            self.handle_primary_click(
                mouse,
                display,
                hits,
                sidebar_drag,
                pane_drag,
                boot,
                projection,
                select_requests,
            );
        }
    }
}
