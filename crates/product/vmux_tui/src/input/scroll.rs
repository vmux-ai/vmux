use bevy::ecs::entity::Entity;
use bevy::prelude::MessageWriter;
use bevy_cef::prelude::UiInput;
use vmux_ecs::UiEvent;
use vmux_ecs::event::TermScrollEvent;
use vmux_layout::SelectRequest;
use vmux_layout::event::SideSheetStackActivateRequest;

use crate::session::TuiModals;
use crate::world::{LayoutProjection, TerminalScrollTop};

impl TuiModals<'_, '_> {
    pub(crate) fn clear_terminal_scroll(
        &mut self,
        terminal: Entity,
        projection: &LayoutProjection,
    ) {
        if projection.terminal_scroll_top(terminal).is_none() {
            return;
        }
        let total = projection.terminal_total_rows(terminal).unwrap_or(0);
        self.commands.entity(terminal).remove::<TerminalScrollTop>();
        self.commands.trigger(UiEvent {
            page: terminal,
            payload: TermScrollEvent {
                top_row: total,
                follow: true,
            },
        });
    }

    pub(crate) fn scroll_terminal(
        &mut self,
        terminal: Entity,
        delta: i32,
        pane_rows: u16,
        projection: &LayoutProjection,
    ) {
        let Some(total_rows) = projection.terminal_total_rows(terminal) else {
            return;
        };
        let tail_top = total_rows.saturating_sub(u32::from(pane_rows));
        let current = projection.terminal_scroll_top(terminal).unwrap_or(tail_top);
        let next = if delta < 0 {
            current.saturating_sub(delta.unsigned_abs())
        } else {
            current.saturating_add(delta as u32).min(tail_top)
        };
        let follow = next >= tail_top;
        if follow {
            self.commands.entity(terminal).remove::<TerminalScrollTop>();
        } else {
            self.commands
                .entity(terminal)
                .insert(TerminalScrollTop(next));
        }
        self.commands.trigger(UiEvent {
            page: terminal,
            payload: TermScrollEvent {
                top_row: next,
                follow,
            },
        });
    }

    pub(super) fn select_pane(
        &mut self,
        pane: Entity,
        projection: &LayoutProjection,
        select_requests: &mut MessageWriter<SelectRequest>,
    ) {
        if let Some(tab) = projection.active_tab() {
            select_requests.write(SelectRequest { root: tab, pane });
        }
        if let Some(webview) = projection.layout_entity()
            && let Some(stack) = projection.active_stack_of(pane)
        {
            self.commands.trigger(UiInput {
                webview,
                payload: SideSheetStackActivateRequest {
                    pane_id: pane.to_bits(),
                    stack_id: stack.to_bits(),
                },
            });
        }
    }
}
