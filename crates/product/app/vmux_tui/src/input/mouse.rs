use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use bevy_ecs::system::SystemParam;
use bevy_window::PrimaryWindow;
use vmux_api::protocol::{ClientMessage, ProcessId};
use vmux_api::terminal::TermSelectionRange;
use vmux_layout::SelectRequest;
use vmux_layout::settings::LayoutSettings;
use vmux_transport::ServiceRequest;

use crate::render::HitMap;
use crate::session::{
    PaneResizeDrag, PaneWeightResize, SessionInputSet, SidebarResizeDrag, TuiDisplay,
    TuiInputQueue, TuiModals, TuiTextSelectAnchor, TuiTextSelectDrag,
};
use crate::terminal::TerminalDriver;
use crate::world::{BootConfig, LayoutProjection, PaneRect, Rect, TerminalProcessLookup};

use super::{CsiInput, MouseEvent, RawKeyInput};

pub(crate) struct TuiMousePlugin;

impl Plugin for TuiMousePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PreUpdate, dispatch_events.in_set(SessionInputSet::Mouse));
    }
}

#[derive(QueryData)]
#[query_data(mutable)]
struct MouseWindow {
    display: &'static mut TuiDisplay,
    queue: &'static mut TuiInputQueue,
    hits: &'static HitMap,
    sidebar_drag: &'static mut SidebarResizeDrag,
    pane_drag: &'static mut PaneResizeDrag,
    text_drag: &'static mut TuiTextSelectDrag,
}

#[derive(SystemParam)]
struct TuiMouseRouter<'w, 's> {
    boot: Query<'w, 's, &'static BootConfig>,
    layout_settings: Query<'w, 's, &'static LayoutSettings>,
    projection: LayoutProjection<'w, 's>,
    modals: TuiModals<'w, 's>,
    select_requests: MessageWriter<'w, SelectRequest>,
    pane_resizes: MessageWriter<'w, PaneWeightResize>,
    service_requests: MessageWriter<'w, ServiceRequest>,
}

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

impl TuiMouseRouter<'_, '_> {
    fn wheel(&mut self, pane: PaneRect, mouse: &MouseEvent) {
        let Some(terminal) = pane.terminal else {
            return;
        };
        let pane_gap = self
            .layout_settings
            .iter()
            .next()
            .is_some_and(|settings| settings.pane.gap > 0.0);
        let lookup = TerminalProcessLookup(&self.projection);
        let up = mouse.button == 64;
        if lookup.forwards_mouse_wheel(terminal)
            && let Some(process_id) = lookup.process_id(terminal)
        {
            let inset = u16::from(pane_gap);
            let col = mouse.col.saturating_sub(pane.rect.x.saturating_add(inset));
            let row = mouse.row.saturating_sub(pane.rect.y.saturating_add(inset));
            self.modals
                .clear_terminal_scroll(terminal, &self.projection);
            self.service_requests
                .write(ServiceRequest(ClientMessage::MouseWheel {
                    process_id,
                    up,
                    col,
                    row,
                    modifiers: 0,
                }));
        } else {
            let delta = if up { -3 } else { 3 };
            let pane_rows = pane.rect.pty_size(pane_gap).1;
            self.modals
                .scroll_terminal(terminal, delta, pane_rows, &self.projection);
        }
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
            let (anchor, clear_msg) = TuiTextSelectAnchor::begin_for(
                pane.rect, pane_gap, mouse, terminal, process_id, forwards, in_copy,
            );
            win.text_drag.active = anchor;
            if let Some(msg) = clear_msg {
                self.service_requests.write(ServiceRequest(msg));
            }
        }
    }

    fn route(&mut self, mouse: &MouseEvent, win: &mut MouseWindowItem<'_, '_>) {
        if mouse.button == 64 || mouse.button == 65 {
            if let Some((_, pane)) = self.modals.pane_at(mouse.col, mouse.row) {
                self.wheel(pane, mouse);
            }
            return;
        }
        if mouse.button & 32 != 0 {
            self.hover(mouse, win.display.focus_follows_mouse);
            return;
        }
        if mouse.pressed && (mouse.button & 3) == 0 {
            self.primary_click(mouse, win);
        }
    }
}

fn dispatch_events(
    mut windows: Query<MouseWindow, With<PrimaryWindow>>,
    mut drivers: Query<&mut TerminalDriver>,
    mut router: TuiMouseRouter,
) {
    let Ok(mut win) = windows.single_mut() else {
        return;
    };
    let Some((mut bytes, flush)) = win.queue.active.take() else {
        return;
    };
    let mut idx = 0usize;
    while idx < bytes.len() {
        if win.display.modal_closed {
            win.queue.chunks.push_front((bytes[idx..].to_vec(), flush));
            return;
        }
        let rest = &bytes[idx..];
        let incomplete = !flush
            && (CsiInput(rest).is_incomplete_escape() || RawKeyInput(rest).is_incomplete_utf8());
        if incomplete {
            if let Ok(mut driver) = drivers.single_mut() {
                driver.pending_input.extend_from_slice(rest);
            }
            return;
        }
        let Some(mouse) = MouseEvent::parse(rest) else {
            break;
        };
        idx += mouse.consumed;
        if let Ok(boot) = router.boot.single()
            && router.modals.handle_modal_mouse(
                &mouse,
                &mut win.display,
                win.hits,
                (&mut win.sidebar_drag, &mut win.pane_drag),
                boot,
                &router.projection,
                &mut router.service_requests,
            )
        {
            continue;
        }
        if (win.sidebar_drag.active.is_some() || !win.pane_drag.targets.is_empty())
            && let Ok(boot) = router.boot.single()
            && router.modals.handle_active_drag(
                &mouse,
                &mut win.display,
                &mut win.sidebar_drag,
                &mut win.pane_drag,
                boot,
                &router.projection,
                &mut router.pane_resizes,
            )
        {
            continue;
        }
        if let Some(anchor) = win.text_drag.active {
            let in_copy = router.projection.focused_terminal_copy_mode();
            let (next, handled, msgs) = anchor.step(&mouse, in_copy);
            win.text_drag.active = next;
            router
                .service_requests
                .write_batch(msgs.into_iter().map(ServiceRequest));
            if handled {
                continue;
            }
        }
        router.route(&mouse, &mut win);
    }
    if idx < bytes.len() {
        bytes.drain(..idx);
        win.queue.active = Some((bytes, flush));
    }
}
