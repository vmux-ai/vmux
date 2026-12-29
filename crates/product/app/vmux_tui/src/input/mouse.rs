use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use bevy_ecs::system::SystemParam;
use vmux_api::protocol::{ClientMessage, ProcessId};
use vmux_api::terminal::TermSelectionRange;
use vmux_layout::SelectRequest;
use vmux_layout::settings::LayoutSettings;
use vmux_transport::ServiceRequest;

use crate::render::HitMap;
use crate::session::{
    PaneResizeDrag, PaneWeightResize, SidebarResizeDrag, TuiDisplay, TuiInputQueue, TuiModals,
    TuiTextSelectAnchor, TuiTextSelectDrag,
};
use crate::world::{BootConfig, LayoutProjection, Rect, TerminalProcessLookup};

use super::MouseEvent;

#[derive(QueryData)]
#[query_data(mutable)]
pub(crate) struct MouseWindow {
    pub(crate) display: &'static mut TuiDisplay,
    pub(crate) queue: &'static mut TuiInputQueue,
    pub(crate) hits: &'static HitMap,
    pub(crate) sidebar_drag: &'static mut SidebarResizeDrag,
    pub(crate) pane_drag: &'static mut PaneResizeDrag,
    pub(crate) text_drag: &'static mut TuiTextSelectDrag,
}

#[derive(SystemParam)]
pub(crate) struct TuiMouseRouter<'w, 's> {
    boot: Query<'w, 's, &'static BootConfig>,
    pub(crate) layout_settings: Query<'w, 's, &'static LayoutSettings>,
    pub(crate) projection: LayoutProjection<'w, 's>,
    pub(crate) modals: TuiModals<'w, 's>,
    select_requests: MessageWriter<'w, SelectRequest>,
    pane_resizes: MessageWriter<'w, PaneWeightResize>,
    pub(crate) service_requests: MessageWriter<'w, ServiceRequest>,
}

struct PaneLocalCell(u16, u16);

impl From<(Rect, u16, u16, u16)> for PaneLocalCell {
    fn from((rect, inset, col, row): (Rect, u16, u16, u16)) -> Self {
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
        Self(
            col.clamp(min_x, max_x) - min_x,
            row.clamp(min_y, max_y) - min_y,
        )
    }
}

impl TryFrom<(Rect, bool, &MouseEvent, Entity, ProcessId, bool, bool)> for TuiTextSelectAnchor {
    type Error = ();

    fn try_from(
        (pane_rect, pane_gap, mouse, terminal, process_id, forwards_mouse, in_copy_mode): (
            Rect,
            bool,
            &MouseEvent,
            Entity,
            ProcessId,
            bool,
            bool,
        ),
    ) -> Result<Self, ()> {
        let shift = (mouse.button & 4) != 0;
        if forwards_mouse && !shift && !in_copy_mode {
            return Err(());
        }
        let inset = u16::from(pane_gap);
        let PaneLocalCell(start_col, start_row) =
            PaneLocalCell::from((pane_rect, inset, mouse.col, mouse.row));
        Ok(Self {
            terminal,
            process_id,
            pane_rect,
            inset,
            start_col,
            start_row,
            dragged: false,
            entered_copy_mode: false,
        })
    }
}

impl TuiTextSelectAnchor {
    pub(crate) fn step(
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
        let PaneLocalCell(col, row) =
            PaneLocalCell::from((self.pane_rect, self.inset, mouse.col, mouse.row));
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

impl TuiMouseRouter<'_, '_> {
    pub(crate) fn try_modal_or_drag(
        &mut self,
        mouse: &MouseEvent,
        win: &mut MouseWindowItem<'_, '_>,
    ) -> bool {
        let Ok(boot) = self.boot.single() else {
            return false;
        };
        if self.modals.handle_modal_mouse(
            mouse,
            &mut win.display,
            win.hits,
            (&mut win.sidebar_drag, &mut win.pane_drag),
            boot,
            &self.projection,
            &mut self.service_requests,
        ) {
            return true;
        }
        (win.sidebar_drag.active.is_some() || !win.pane_drag.targets.is_empty())
            && self.modals.handle_active_drag(
                mouse,
                &mut win.display,
                &mut win.sidebar_drag,
                &mut win.pane_drag,
                boot,
                &self.projection,
                &mut self.pane_resizes,
            )
    }

    fn hover(&mut self, mouse: &MouseEvent, focus_follows_mouse: bool) {
        if focus_follows_mouse
            && (mouse.button & 3) == 3
            && let Some((entity, pane)) = self.modals.pane_at(mouse.col, mouse.row)
            && !pane.focused
        {
            self.modals
                .select_pane(entity, None, &self.projection, &mut self.select_requests);
        }
    }

    fn primary_click(&mut self, mouse: &MouseEvent, win: &mut MouseWindowItem<'_, '_>) {
        if let Ok(boot) = self.boot.single()
            && self.modals.handle_primary_click(
                mouse,
                &mut win.display,
                win.hits,
                (&mut win.sidebar_drag, &mut win.pane_drag),
                boot,
                &self.projection,
                &mut self.select_requests,
            )
        {
            return;
        }
        if let Some((_, pane)) = self.modals.pane_at(mouse.col, mouse.row)
            && let Some(terminal) = pane.terminal
            && let Some(process_id) = TerminalProcessLookup(&self.projection).process_id(terminal)
        {
            let pane_gap = self
                .layout_settings
                .iter()
                .next()
                .is_some_and(|settings| settings.pane.gap > 0.0);
            let forwards = TerminalProcessLookup(&self.projection).forwards_mouse_wheel(terminal);
            let in_copy = self.projection.focused_terminal_copy_mode();
            win.text_drag.active = TuiTextSelectAnchor::try_from((
                pane.rect, pane_gap, mouse, terminal, process_id, forwards, in_copy,
            ))
            .ok();
            if win.text_drag.active.is_some() {
                self.service_requests
                    .write(ServiceRequest(ClientMessage::SetSelection {
                        process_id,
                        range: None,
                    }));
            }
        }
    }

    pub(crate) fn route(&mut self, mouse: &MouseEvent, win: &mut MouseWindowItem<'_, '_>) {
        if mouse.button & 32 != 0 {
            self.hover(mouse, win.display.focus_follows_mouse);
            return;
        }
        if mouse.pressed && (mouse.button & 3) == 0 {
            self.primary_click(mouse, win);
        }
    }
}
