use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use bevy_window::PrimaryWindow;
use vmux_api::protocol::ClientMessage;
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
use crate::world::{BootConfig, LayoutProjection, Rect, TerminalProcessLookup};

use super::{CsiInput, MouseEvent, RawKeyInput};

pub(crate) struct TuiMouseInputPlugin;

impl Plugin for TuiMouseInputPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(apply_wheel)
            .add_observer(apply_hover)
            .add_systems(
                PreUpdate,
                (consume, ApplyDeferred)
                    .chain()
                    .in_set(SessionInputSet::Mouse),
            );
    }
}

#[derive(Event)]
struct WheelInput(u16, u16, bool);

#[derive(Event)]
struct HoverInput(u16, u16);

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

impl
    TryFrom<(
        &TuiModals<'_, '_>,
        &LayoutProjection<'_, '_>,
        &MouseEvent,
        bool,
    )> for TuiTextSelectAnchor
{
    type Error = ();

    fn try_from(
        (modals, projection, mouse, pane_gap): (
            &TuiModals<'_, '_>,
            &LayoutProjection<'_, '_>,
            &MouseEvent,
            bool,
        ),
    ) -> Result<Self, ()> {
        let (_, pane) = modals.pane_at(mouse.col, mouse.row).ok_or(())?;
        let terminal = pane.terminal.ok_or(())?;
        let lookup = TerminalProcessLookup(projection);
        let process_id = lookup.process_id(terminal).ok_or(())?;
        let forwards_mouse = lookup.forwards_mouse_wheel(terminal);
        let in_copy_mode = projection.focused_terminal_copy_mode();
        let shift = (mouse.button & 4) != 0;
        if forwards_mouse && !shift && !in_copy_mode {
            return Err(());
        }
        let inset = u16::from(pane_gap);
        let PaneLocalCell(start_col, start_row) =
            PaneLocalCell::from((pane.rect, inset, mouse.col, mouse.row));
        Ok(Self {
            terminal,
            process_id,
            pane_rect: pane.rect,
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

fn consume(
    mut windows: Query<MouseWindow, With<PrimaryWindow>>,
    mut drivers: Query<&mut TerminalDriver>,
    configs: Query<(Option<&BootConfig>, Option<&LayoutSettings>)>,
    proj: LayoutProjection,
    mut modals: TuiModals,
    mut selects: MessageWriter<SelectRequest>,
    mut resizes: MessageWriter<PaneWeightResize>,
    mut reqs: MessageWriter<ServiceRequest>,
) {
    let Ok(mut win) = windows.single_mut() else {
        return;
    };
    let Some((mut bytes, flush)) = win.queue.active.take() else {
        return;
    };
    let boot = configs.iter().find_map(|(b, _)| b);
    let pane_gap = configs
        .iter()
        .any(|(_, s)| s.is_some_and(|s| s.pane.gap > 0.0));
    let mut idx = 0usize;
    while idx < bytes.len() {
        if win.display.modal_closed {
            win.queue.chunks.push_front((bytes[idx..].to_vec(), flush));
            return;
        }
        let rest = &bytes[idx..];
        if !flush
            && (CsiInput(rest).is_incomplete_escape() || RawKeyInput(rest).is_incomplete_utf8())
        {
            if let Ok(mut driver) = drivers.single_mut() {
                driver.pending_input.extend_from_slice(rest);
            }
            return;
        }
        let Some(m) = MouseEvent::parse(rest) else {
            break;
        };
        idx += m.consumed;
        let (d, s, p) = (&mut win.display, &mut win.sidebar_drag, &mut win.pane_drag);
        let h = win.hits;
        if let Some(b) = boot {
            let drag = s.active.is_some() || !p.targets.is_empty();
            if modals.handle_modal_mouse(&m, d, h, (s, p), b, &proj, &mut reqs)
                || (drag && modals.handle_active_drag(&m, d, s, p, b, &proj, &mut resizes))
            {
                continue;
            }
        }
        if let Some(anchor) = win.text_drag.active {
            let (next, handled, msgs) = anchor.step(&m, proj.focused_terminal_copy_mode());
            win.text_drag.active = next;
            reqs.write_batch(msgs.into_iter().map(ServiceRequest));
            if handled {
                continue;
            }
        }
        if matches!(m.button, 64 | 65) {
            modals
                .commands
                .trigger(WheelInput(m.col, m.row, m.button == 64));
            continue;
        }
        if m.button & 32 != 0 {
            if d.focus_follows_mouse && (m.button & 3) == 3 {
                modals.commands.trigger(HoverInput(m.col, m.row));
            }
            continue;
        }
        if !m.pressed || (m.button & 3) != 0 {
            continue;
        }
        if let Some(b) = boot
            && modals.handle_primary_click(&m, d, h, (s, p), b, &proj, &mut selects)
        {
            continue;
        }
        if let Ok(anchor) = TuiTextSelectAnchor::try_from((&modals, &proj, &m, pane_gap)) {
            let process_id = anchor.process_id;
            win.text_drag.active = Some(anchor);
            reqs.write(ServiceRequest(ClientMessage::SetSelection {
                process_id,
                range: None,
            }));
        }
    }
    if idx < bytes.len() {
        bytes.drain(..idx);
        win.queue.active = Some((bytes, flush));
    }
}

fn apply_wheel(
    trigger: On<WheelInput>,
    layout_settings: Query<&LayoutSettings>,
    projection: LayoutProjection,
    mut modals: TuiModals,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    let WheelInput(col, row, up) = *trigger.event();
    let Some((_, pane)) = modals.pane_at(col, row) else {
        return;
    };
    let Some(terminal) = pane.terminal else {
        return;
    };
    let pane_gap = layout_settings
        .iter()
        .next()
        .is_some_and(|s| s.pane.gap > 0.0);
    let lookup = TerminalProcessLookup(&projection);
    if lookup.forwards_mouse_wheel(terminal)
        && let Some(process_id) = lookup.process_id(terminal)
    {
        let inset = u16::from(pane_gap);
        modals.clear_terminal_scroll(terminal, &projection);
        service_requests.write(ServiceRequest(ClientMessage::MouseWheel {
            process_id,
            up,
            col: col.saturating_sub(pane.rect.x.saturating_add(inset)),
            row: row.saturating_sub(pane.rect.y.saturating_add(inset)),
            modifiers: 0,
        }));
    } else {
        let delta = if up { -3 } else { 3 };
        modals.scroll_terminal(terminal, delta, pane.rect.pty_size(pane_gap).1, &projection);
    }
}

fn apply_hover(
    trigger: On<HoverInput>,
    projection: LayoutProjection,
    mut modals: TuiModals,
    mut select_requests: MessageWriter<SelectRequest>,
) {
    let HoverInput(col, row) = *trigger.event();
    if let Some((entity, pane)) = modals.pane_at(col, row)
        && !pane.focused
    {
        modals.select_pane(entity, None, &projection, &mut select_requests);
    }
}
