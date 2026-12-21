use std::time::{Duration, Instant};

use bevy::prelude::*;
use vmux_api::protocol::{ClientMessage, ProcessId};
use vmux_ecs::service::ServiceRequest;
use vmux_ecs::{UiEvent, UiIpcEventPlugin};

use crate::Terminal;
use crate::event::{MOD_ALT, MOD_CTRL, MOD_SHIFT, TermMouseEvent, TermSelectionRange};

use super::state::{CopyModeState, TerminalCopyMode, TerminalMode};

pub(super) struct MousePlugin;

impl Plugin for MousePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiIpcEventPlugin::<(TermMouseEvent,)>::default())
            .add_observer(term);
    }
}

#[derive(Component, Default, Clone, Debug)]
pub(crate) struct TerminalMouseState {
    last_click: Option<MouseClickRecord>,
    drag_active: bool,
    drag_visual_active: bool,
    last_extend_cell: Option<(u16, u16)>,
    pending_anchor: Option<(u16, u16)>,
}

#[derive(Clone, Copy, Debug)]
struct MouseClickRecord {
    when: Instant,
    col: u16,
    row: u16,
    count: u8,
}

struct MouseSession<'a>(&'a mut TerminalMouseState);

impl MouseSession<'_> {
    fn apply(
        &mut self,
        process_id: ProcessId,
        event: &TermMouseEvent,
        mouse_capture: bool,
        now: Instant,
        copy_mode: &mut TerminalCopyMode,
    ) -> Vec<ClientMessage> {
        let shift = event.modifiers & MOD_SHIFT != 0;
        let select_mode = (event.button == 0 && (!mouse_capture || shift))
            || (self.0.drag_active && (event.moving || !event.pressed));
        if !select_mode {
            return MousePress(self.0).forward_captured(process_id, event, mouse_capture);
        }
        if event.pressed && !event.moving {
            return vec![MousePress(self.0).handle_press(
                process_id,
                event,
                shift && !mouse_capture,
                now,
            )];
        }
        if event.moving && self.0.drag_active {
            return self.handle_drag(process_id, event, copy_mode);
        }
        if !event.pressed {
            return self.handle_release(process_id, copy_mode);
        }
        Vec::new()
    }

    fn handle_drag(
        &mut self,
        process_id: ProcessId,
        event: &TermMouseEvent,
        copy_mode: &mut TerminalCopyMode,
    ) -> Vec<ClientMessage> {
        if self.0.last_extend_cell == Some((event.col, event.row)) {
            return Vec::new();
        }
        self.0.last_extend_cell = Some((event.col, event.row));
        if let Some((start_col, start_row)) = self.0.pending_anchor.take() {
            let enter_copy_mode = !copy_mode.active;
            self.0.drag_visual_active = enter_copy_mode;
            let mut messages = Vec::with_capacity(2);
            if enter_copy_mode {
                CopyModeState(copy_mode).set(true);
                messages.push(ClientMessage::EnterCopyMode { process_id });
            }
            messages.push(ClientMessage::SetSelection {
                process_id,
                range: Some(TermSelectionRange {
                    start_col,
                    start_row,
                    end_col: event.col,
                    end_row: event.row,
                    is_block: false,
                }),
            });
            return messages;
        }
        vec![ClientMessage::ExtendSelectionTo {
            process_id,
            col: event.col,
            row: event.row,
        }]
    }

    fn handle_release(
        &mut self,
        process_id: ProcessId,
        copy_mode: &mut TerminalCopyMode,
    ) -> Vec<ClientMessage> {
        let messages = if self.0.drag_visual_active {
            CopyModeState(copy_mode).set(false);
            vec![ClientMessage::ExitCopyMode { process_id }]
        } else {
            Vec::new()
        };
        self.0.drag_active = false;
        self.0.drag_visual_active = false;
        self.0.last_extend_cell = None;
        self.0.pending_anchor = None;
        messages
    }
}

struct MousePress<'a>(&'a mut TerminalMouseState);

impl MousePress<'_> {
    const MULTI_CLICK_WINDOW: Duration = Duration::from_millis(300);
    const MULTI_CLICK_CELL_TOLERANCE: i32 = 1;

    fn forward_captured(
        &self,
        process_id: ProcessId,
        event: &TermMouseEvent,
        mouse_capture: bool,
    ) -> Vec<ClientMessage> {
        if !mouse_capture {
            return Vec::new();
        }
        vec![ClientMessage::ProcessInput {
            process_id,
            data: Vec::from(SgrMouse(event)),
        }]
    }

    fn handle_press(
        &mut self,
        process_id: ProcessId,
        event: &TermMouseEvent,
        shift: bool,
        now: Instant,
    ) -> ClientMessage {
        let count = match self.0.last_click {
            Some(previous)
                if now.duration_since(previous.when) <= Self::MULTI_CLICK_WINDOW
                    && (previous.col as i32 - event.col as i32).abs()
                        <= Self::MULTI_CLICK_CELL_TOLERANCE
                    && (previous.row as i32 - event.row as i32).abs()
                        <= Self::MULTI_CLICK_CELL_TOLERANCE =>
            {
                if previous.count >= 3 {
                    1
                } else {
                    previous.count + 1
                }
            }
            _ => 1,
        };
        self.0.last_click = Some(MouseClickRecord {
            when: now,
            col: event.col,
            row: event.row,
            count,
        });
        self.0.drag_active = count == 1;
        self.0.drag_visual_active = false;
        self.0.last_extend_cell = Some((event.col, event.row));

        match count {
            1 if shift => {
                self.0.pending_anchor = None;
                ClientMessage::ExtendSelectionTo {
                    process_id,
                    col: event.col,
                    row: event.row,
                }
            }
            1 => {
                self.0.pending_anchor = Some((event.col, event.row));
                ClientMessage::SetSelection {
                    process_id,
                    range: None,
                }
            }
            2 => {
                self.0.pending_anchor = None;
                ClientMessage::SelectWordAt {
                    process_id,
                    col: event.col,
                    row: event.row,
                }
            }
            _ => {
                self.0.pending_anchor = None;
                ClientMessage::SelectLineAt {
                    process_id,
                    row: event.row,
                }
            }
        }
    }
}

struct SgrMouse<'a>(&'a TermMouseEvent);

impl From<SgrMouse<'_>> for Vec<u8> {
    fn from(mouse: SgrMouse<'_>) -> Self {
        let mut button = u32::from(mouse.0.button) + if mouse.0.moving { 32 } else { 0 };
        if mouse.0.modifiers & MOD_SHIFT != 0 {
            button += 4;
        }
        if mouse.0.modifiers & MOD_ALT != 0 {
            button += 8;
        }
        if mouse.0.modifiers & MOD_CTRL != 0 {
            button += 16;
        }
        let suffix = if mouse.0.pressed { 'M' } else { 'm' };
        let col = u32::from(mouse.0.col) + 1;
        let row = u32::from(mouse.0.row) + 1;
        format!("\x1b[<{button};{col};{row}{suffix}").into_bytes()
    }
}

fn term(
    trigger: On<UiEvent<TermMouseEvent>>,
    mut terminals: Query<
        (
            &ProcessId,
            &mut TerminalMode,
            &mut TerminalMouseState,
            &mut TerminalCopyMode,
        ),
        With<Terminal>,
    >,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    let entity = trigger.event_target();
    let event = &trigger.payload;
    let Ok((process_id, mut mode, mut selection, mut copy_mode)) = terminals.get_mut(entity) else {
        return;
    };
    let process_id = *process_id;

    if event.button == 64 || event.button == 65 {
        service_requests.write(ServiceRequest(ClientMessage::MouseWheel {
            process_id,
            up: event.button == 64,
            col: event.col,
            row: event.row,
            modifiers: event.modifiers,
        }));
        return;
    }

    for message in MouseSession(&mut selection).apply(
        process_id,
        event,
        mode.mouse_capture,
        Instant::now(),
        &mut copy_mode,
    ) {
        if matches!(message, ClientMessage::ExitCopyMode { .. }) {
            mode.copy_mode = false;
        }
        service_requests.write(ServiceRequest(message));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MouseTest;

    impl MouseTest {
        fn event(button: u8, col: u16, row: u16, pressed: bool, moving: bool) -> TermMouseEvent {
            TermMouseEvent {
                button,
                col,
                row,
                modifiers: 0,
                pressed,
                moving,
            }
        }
    }

    #[test]
    fn drag_enters_visual_mode_on_first_motion_and_exits_on_release() {
        let mut state = TerminalMouseState::default();
        let mut copy_mode = TerminalCopyMode::default();
        let process_id = ProcessId([1; 16]);
        let now = Instant::now();

        let down = MouseTest::event(0, 2, 3, true, false);
        let down_messages =
            MouseSession(&mut state).apply(process_id, &down, false, now, &mut copy_mode);
        assert!(matches!(
            down_messages.as_slice(),
            [ClientMessage::SetSelection {
                process_id: pid,
                range: None,
            }] if *pid == process_id
        ));
        assert!(!copy_mode.active);

        let drag = MouseTest::event(0, 5, 3, true, true);
        let drag_messages = MouseSession(&mut state).apply(
            process_id,
            &drag,
            false,
            now + Duration::from_millis(10),
            &mut copy_mode,
        );
        assert!(matches!(
            drag_messages.as_slice(),
            [
                ClientMessage::EnterCopyMode { process_id: pid1 },
                ClientMessage::SetSelection {
                    process_id: pid2,
                    range: Some(TermSelectionRange {
                        start_col: 2,
                        start_row: 3,
                        end_col: 5,
                        end_row: 3,
                        is_block: false,
                    }),
                },
            ] if *pid1 == process_id && *pid2 == process_id
        ));
        assert!(copy_mode.active);

        let release = MouseTest::event(0, 5, 3, false, false);
        let release_messages = MouseSession(&mut state).apply(
            process_id,
            &release,
            false,
            now + Duration::from_millis(20),
            &mut copy_mode,
        );
        assert!(matches!(
            release_messages.as_slice(),
            [ClientMessage::ExitCopyMode { process_id: pid }] if *pid == process_id
        ));
        assert!(!copy_mode.active);
    }

    #[test]
    fn single_click_never_enters_visual_mode() {
        let mut state = TerminalMouseState::default();
        let mut copy_mode = TerminalCopyMode::default();
        let process_id = ProcessId([2; 16]);
        let now = Instant::now();

        let down = MouseTest::event(0, 2, 3, true, false);
        let down_messages =
            MouseSession(&mut state).apply(process_id, &down, false, now, &mut copy_mode);
        assert!(matches!(
            down_messages.as_slice(),
            [ClientMessage::SetSelection {
                process_id: pid,
                range: None,
            }] if *pid == process_id
        ));

        let release = MouseTest::event(0, 2, 3, false, false);
        let release_messages = MouseSession(&mut state).apply(
            process_id,
            &release,
            false,
            now + Duration::from_millis(20),
            &mut copy_mode,
        );
        assert!(release_messages.is_empty());
        assert!(!copy_mode.active);
    }

    #[test]
    fn captured_mouse_without_shift_still_forwards_drag_motion() {
        let mut state = TerminalMouseState::default();
        let mut copy_mode = TerminalCopyMode::default();
        let process_id = ProcessId([3; 16]);
        let event = MouseTest::event(0, 4, 5, true, true);
        let expected = b"\x1b[<32;5;6M".to_vec();
        let messages = MouseSession(&mut state).apply(
            process_id,
            &event,
            true,
            Instant::now(),
            &mut copy_mode,
        );
        assert!(matches!(
            messages.as_slice(),
            [ClientMessage::ProcessInput {
                process_id: pid,
                data,
            }] if *pid == process_id && *data == expected
        ));
    }

    #[test]
    fn hover_motion_without_app_capture_is_not_forwarded() {
        let mut state = TerminalMouseState::default();
        let mut copy_mode = TerminalCopyMode::default();
        let process_id = ProcessId([4; 16]);
        let hover = MouseTest::event(3, 9, 4, true, true);
        assert!(
            MouseSession(&mut state)
                .apply(process_id, &hover, false, Instant::now(), &mut copy_mode)
                .is_empty()
        );
    }

    #[test]
    fn hover_motion_with_app_capture_is_forwarded() {
        let mut state = TerminalMouseState::default();
        let mut copy_mode = TerminalCopyMode::default();
        let process_id = ProcessId([5; 16]);
        let hover = MouseTest::event(3, 9, 4, true, true);
        let expected = b"\x1b[<35;10;5M".to_vec();
        let messages = MouseSession(&mut state).apply(
            process_id,
            &hover,
            true,
            Instant::now(),
            &mut copy_mode,
        );
        assert!(matches!(
            messages.as_slice(),
            [ClientMessage::ProcessInput {
                process_id: pid,
                data,
            }] if *pid == process_id && *data == expected
        ));
    }

    #[test]
    fn releasing_shift_before_mouse_button_still_exits_copy_mode() {
        let mut state = TerminalMouseState::default();
        let mut copy_mode = TerminalCopyMode::default();
        let process_id = ProcessId([6; 16]);
        let now = Instant::now();

        let mut down = MouseTest::event(0, 1, 1, true, false);
        down.modifiers = MOD_SHIFT;
        let _ = MouseSession(&mut state).apply(process_id, &down, true, now, &mut copy_mode);

        let mut drag = MouseTest::event(0, 5, 1, true, true);
        drag.modifiers = MOD_SHIFT;
        let _ = MouseSession(&mut state).apply(
            process_id,
            &drag,
            true,
            now + Duration::from_millis(10),
            &mut copy_mode,
        );
        assert!(copy_mode.active);

        let release_without_shift = MouseTest::event(0, 5, 1, false, false);
        let messages = MouseSession(&mut state).apply(
            process_id,
            &release_without_shift,
            true,
            now + Duration::from_millis(20),
            &mut copy_mode,
        );
        assert!(!copy_mode.active);
        assert!(
            messages
                .iter()
                .any(|msg| matches!(msg, ClientMessage::ExitCopyMode { .. }))
        );
    }

    #[test]
    fn sgr_mouse_encoding_does_not_overflow_max_button_or_coords() {
        let mut event = MouseTest::event(u8::MAX, u16::MAX, u16::MAX, true, true);
        event.modifiers = MOD_SHIFT | MOD_ALT | MOD_CTRL;
        assert_eq!(
            Vec::from(SgrMouse(&event)),
            format!(
                "\x1b[<315;{};{}M",
                u32::from(u16::MAX) + 1,
                u32::from(u16::MAX) + 1
            )
            .into_bytes()
        );
    }
}
