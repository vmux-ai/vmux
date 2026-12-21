use bevy::ecs::system::SystemParam;
use bevy::prelude::{Entity, MessageWriter};
use vmux_api::protocol::{ClientMessage, ProcessId};
use vmux_api::terminal::TermSelectionRange;
use vmux_ecs::service::ServiceRequest;
use vmux_layout::SelectRequest;
use vmux_layout::settings::LayoutSettings;

use crate::render::HitMap;
use crate::session::{
    PaneResizeDrag, PaneWeightResize, SidebarResizeDrag, TuiDisplay, TuiModals,
    TuiTextSelectAnchor, TuiTextSelectDrag,
};
use crate::world::{BootConfig, LayoutProjection, PaneRect, Rect, TerminalProcessLookup};

use super::MouseEvent;

impl TuiTextSelectAnchor {
    fn pane_local_cell(rect: Rect, inset: u16, col: u16, row: u16) -> (u16, u16) {
        let min_x = rect.x.saturating_add(inset);
        let min_y = rect.y.saturating_add(inset);
        let max_x = rect
            .x
            .saturating_add(rect.w)
            .saturating_sub(inset + 1)
            .max(min_x);
        let max_y = rect
            .y
            .saturating_add(rect.h)
            .saturating_sub(inset + 1)
            .max(min_y);
        (
            col.clamp(min_x, max_x) - min_x,
            row.clamp(min_y, max_y) - min_y,
        )
    }

    fn begin_for(
        pane_rect: Rect,
        pane_gap: bool,
        mouse: &MouseEvent,
        terminal: Entity,
        process_id: ProcessId,
        forwards_mouse: bool,
        in_copy_mode: bool,
    ) -> (Option<Self>, Option<ClientMessage>) {
        let shift = (mouse.button & 4) != 0;
        if forwards_mouse && !shift && !in_copy_mode {
            return (None, None);
        }
        let inset = u16::from(pane_gap);
        let (start_col, start_row) = Self::pane_local_cell(pane_rect, inset, mouse.col, mouse.row);
        let anchor = Self {
            terminal,
            process_id,
            pane_rect,
            inset,
            start_col,
            start_row,
            dragged: false,
            entered_copy_mode: false,
        };
        (
            Some(anchor),
            Some(ClientMessage::SetSelection {
                process_id,
                range: None,
            }),
        )
    }

    fn step(
        mut self,
        mouse: &MouseEvent,
        in_copy_mode: bool,
    ) -> (Option<Self>, bool, Vec<ClientMessage>) {
        let process_id = self.process_id;
        let mut msgs = Vec::new();
        if !mouse.pressed {
            if self.dragged {
                msgs.push(ClientMessage::GetSelectionText { process_id });
                if self.entered_copy_mode {
                    msgs.push(ClientMessage::ExitCopyMode { process_id });
                }
            }
            return (None, true, msgs);
        }
        if mouse.button & 32 == 0 || (mouse.button & 3) != 0 {
            return (Some(self), false, msgs);
        }
        let (col, row) = Self::pane_local_cell(self.pane_rect, self.inset, mouse.col, mouse.row);
        if self.dragged {
            msgs.push(ClientMessage::ExtendSelectionTo {
                process_id,
                col,
                row,
            });
        } else if (col, row) != (self.start_col, self.start_row) {
            self.dragged = true;
            if !in_copy_mode {
                self.entered_copy_mode = true;
                msgs.push(ClientMessage::EnterCopyMode { process_id });
            }
            let range = TermSelectionRange {
                start_col: self.start_col,
                start_row: self.start_row,
                end_col: col,
                end_row: row,
                is_block: false,
            };
            msgs.push(ClientMessage::SetSelection {
                process_id,
                range: Some(range),
            });
        }
        (Some(self), true, msgs)
    }
}

#[derive(SystemParam)]
pub(crate) struct TuiMouseRouter<'w> {
    pub(crate) select_requests: MessageWriter<'w, SelectRequest>,
    pub(crate) pane_resizes: MessageWriter<'w, PaneWeightResize>,
}

impl TuiMouseRouter<'_> {
    fn wheel(
        pane: PaneRect,
        pane_gap: bool,
        mouse: &MouseEvent,
        modals: &mut TuiModals,
        projection: &LayoutProjection,
        service_requests: &mut MessageWriter<ServiceRequest>,
    ) {
        let Some(terminal) = pane.terminal else {
            return;
        };
        let lookup = TerminalProcessLookup(projection);
        let up = mouse.button == 64;
        if lookup.forwards_mouse_wheel(terminal)
            && let Some(process_id) = lookup.process_id(terminal)
        {
            let inset = u16::from(pane_gap);
            let col = mouse.col.saturating_sub(pane.rect.x.saturating_add(inset));
            let row = mouse.row.saturating_sub(pane.rect.y.saturating_add(inset));
            modals.clear_terminal_scroll(terminal, projection);
            service_requests.write(ServiceRequest(ClientMessage::MouseWheel {
                process_id,
                up,
                col,
                row,
                modifiers: 0,
            }));
        } else {
            let delta = if up { -3 } else { 3 };
            let pane_rows = pane.rect.pty_size(pane_gap).1;
            modals.scroll_terminal(terminal, delta, pane_rows, projection);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn route(
        &mut self,
        pane_gap: bool,
        mouse: &MouseEvent,
        modals: &mut TuiModals,
        display: &mut TuiDisplay,
        hits: &HitMap,
        sidebar_drag: &mut SidebarResizeDrag,
        pane_drag: &mut PaneResizeDrag,
        text_drag: &mut TuiTextSelectDrag,
        boot: &BootConfig,
        projection: &LayoutProjection,
        service_requests: &mut MessageWriter<ServiceRequest>,
    ) {
        if mouse.button == 64 || mouse.button == 65 {
            if let Some((_, pane)) = modals.pane_at(mouse.col, mouse.row) {
                Self::wheel(pane, pane_gap, mouse, modals, projection, service_requests);
            }
            return;
        }
        if mouse.button & 32 != 0 {
            if display.focus_follows_mouse
                && (mouse.button & 3) == 3
                && let Some((entity, pane)) = modals.pane_at(mouse.col, mouse.row)
                && !pane.focused
            {
                modals.select_pane(entity, None, projection, &mut self.select_requests);
            }
            return;
        }
        if mouse.pressed && (mouse.button & 3) == 0 {
            if modals.handle_primary_click(
                mouse,
                display,
                hits,
                sidebar_drag,
                pane_drag,
                boot,
                projection,
                &mut self.select_requests,
            ) {
                return;
            }
            if let Some((_, pane)) = modals.pane_at(mouse.col, mouse.row)
                && let Some(terminal) = pane.terminal
                && let Some(process_id) = TerminalProcessLookup(projection).process_id(terminal)
            {
                let forwards = TerminalProcessLookup(projection).forwards_mouse_wheel(terminal);
                let in_copy = projection.focused_terminal_copy_mode();
                let (anchor, clear_msg) = TuiTextSelectAnchor::begin_for(
                    pane.rect, pane_gap, mouse, terminal, process_id, forwards, in_copy,
                );
                text_drag.active = anchor;
                if let Some(msg) = clear_msg {
                    service_requests.write(ServiceRequest(msg));
                }
            }
        }
    }
}

impl TuiModals<'_, '_> {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn handle_mouse(
        &mut self,
        mouse: &MouseEvent,
        display: &mut TuiDisplay,
        hits: &HitMap,
        sidebar_drag: &mut SidebarResizeDrag,
        pane_drag: &mut PaneResizeDrag,
        text_drag: &mut TuiTextSelectDrag,
        boot: &BootConfig,
        layout_settings: &LayoutSettings,
        projection: &LayoutProjection,
        router: &mut TuiMouseRouter,
        service_requests: &mut MessageWriter<ServiceRequest>,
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
                &mut router.pane_resizes,
            )
        {
            return;
        }
        if let Some(anchor) = text_drag.active {
            let (next, handled, msgs) = anchor.step(mouse, projection.focused_terminal_copy_mode());
            text_drag.active = next;
            for msg in msgs {
                service_requests.write(ServiceRequest(msg));
            }
            if handled {
                return;
            }
        }
        router.route(
            layout_settings.pane.gap > 0.0,
            mouse,
            self,
            display,
            hits,
            sidebar_drag,
            pane_drag,
            text_drag,
            boot,
            projection,
            service_requests,
        );
    }
}
