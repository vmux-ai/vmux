use std::time::{Duration, Instant};

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use vmux_api::protocol::{ClientMessage, ProcessId};
use vmux_ecs::service::ServiceRequest;
use vmux_ecs::time::{Clock, ClockOps};
use vmux_ecs::{UiEvent, UiIpcEventPlugin};

use crate::Terminal;
use crate::event::{MOD_ALT, MOD_CTRL, MOD_SHIFT, TermMouseEvent, TermSelectionRange};

use super::state::{TerminalCopyMode, TerminalMode};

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

#[derive(SystemParam)]
struct MouseSelection<'w> {
    service_requests: MessageWriter<'w, ServiceRequest>,
}

impl MouseSelection<'_> {
    const MULTI_CLICK_WINDOW: Duration = Duration::from_millis(300);
    const MULTI_CLICK_CELL_TOLERANCE: i32 = 1;

    fn press(
        &mut self,
        state: &mut TerminalMouseState,
        process_id: ProcessId,
        event: &TermMouseEvent,
        shift: bool,
        now: Option<Instant>,
    ) {
        let count = match (now, state.last_click) {
            (Some(now), Some(previous))
                if now.duration_since(previous.when) <= Self::MULTI_CLICK_WINDOW
                    && (previous.col as i32 - event.col as i32).abs()
                        <= Self::MULTI_CLICK_CELL_TOLERANCE
                    && (previous.row as i32 - event.row as i32).abs()
                        <= Self::MULTI_CLICK_CELL_TOLERANCE =>
            {
                (previous.count % 3) + 1
            }
            _ => 1,
        };
        state.last_click = now.map(|when| MouseClickRecord {
            when,
            col: event.col,
            row: event.row,
            count,
        });
        state.drag_active = count == 1;
        state.drag_visual_active = false;
        state.last_extend_cell = Some((event.col, event.row));
        state.pending_anchor = (count == 1 && !shift).then_some((event.col, event.row));
        let message = match count {
            1 if shift => ClientMessage::ExtendSelectionTo {
                process_id,
                col: event.col,
                row: event.row,
            },
            1 => ClientMessage::SetSelection {
                process_id,
                range: None,
            },
            2 => ClientMessage::SelectWordAt {
                process_id,
                col: event.col,
                row: event.row,
            },
            _ => ClientMessage::SelectLineAt {
                process_id,
                row: event.row,
            },
        };
        self.service_requests.write(ServiceRequest(message));
    }

    fn drag(
        &mut self,
        state: &mut TerminalMouseState,
        process_id: ProcessId,
        event: &TermMouseEvent,
        copy_mode: &mut TerminalCopyMode,
    ) {
        if state.last_extend_cell == Some((event.col, event.row)) {
            return;
        }
        state.last_extend_cell = Some((event.col, event.row));
        if let Some((start_col, start_row)) = state.pending_anchor.take() {
            let enter_copy_mode = !copy_mode.active;
            state.drag_visual_active = enter_copy_mode;
            if enter_copy_mode {
                copy_mode.active = true;
                self.service_requests
                    .write(ServiceRequest(ClientMessage::EnterCopyMode { process_id }));
            }
            self.service_requests
                .write(ServiceRequest(ClientMessage::SetSelection {
                    process_id,
                    range: Some(TermSelectionRange {
                        start_col,
                        start_row,
                        end_col: event.col,
                        end_row: event.row,
                        is_block: false,
                    }),
                }));
            return;
        }
        self.service_requests
            .write(ServiceRequest(ClientMessage::ExtendSelectionTo {
                process_id,
                col: event.col,
                row: event.row,
            }));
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
    clock: Option<Res<Clock>>,
    mut mouse: MouseSelection,
) {
    let entity = trigger.event_target();
    let event = &trigger.payload;
    let Ok((process_id, mut mode, mut selection, mut copy_mode)) = terminals.get_mut(entity) else {
        return;
    };
    let process_id = *process_id;

    if event.button == 64 || event.button == 65 {
        mouse
            .service_requests
            .write(ServiceRequest(ClientMessage::MouseWheel {
                process_id,
                up: event.button == 64,
                col: event.col,
                row: event.row,
                modifiers: event.modifiers,
            }));
        return;
    }

    let shift = event.modifiers & MOD_SHIFT != 0;
    let select_mode = (event.button == 0 && (!mode.mouse_capture || shift))
        || (selection.drag_active && (event.moving || !event.pressed));
    if !select_mode {
        if mode.mouse_capture {
            mouse
                .service_requests
                .write(ServiceRequest(ClientMessage::ProcessInput {
                    process_id,
                    data: Vec::from(SgrMouse(event)),
                }));
        }
        return;
    }
    if event.pressed && !event.moving {
        let now = clock.as_deref().map(|clock| ClockOps(clock).now());
        mouse.press(
            &mut selection,
            process_id,
            event,
            shift && !mode.mouse_capture,
            now,
        );
        return;
    }
    if event.moving && selection.drag_active {
        mouse.drag(&mut selection, process_id, event, &mut copy_mode);
        return;
    }
    if !event.pressed {
        if selection.drag_visual_active {
            *copy_mode = TerminalCopyMode::default();
            mode.copy_mode = false;
            mouse
                .service_requests
                .write(ServiceRequest(ClientMessage::ExitCopyMode { process_id }));
        }
        selection.drag_active = false;
        selection.drag_visual_active = false;
        selection.last_extend_cell = None;
        selection.pending_anchor = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::message::Messages;

    struct MouseTest {
        app: App,
        clock: Clock,
        terminal: Entity,
        process_id: ProcessId,
    }

    impl MouseTest {
        fn new(process_id: ProcessId, mouse_capture: bool) -> Self {
            let mut app = App::new();
            let clock = Clock::fake(0);
            app.insert_resource(clock.clone())
                .add_message::<ServiceRequest>()
                .add_observer(term);
            let terminal = app
                .world_mut()
                .spawn((
                    Terminal,
                    process_id,
                    TerminalMode {
                        mouse_capture,
                        ..Default::default()
                    },
                    TerminalMouseState::default(),
                    TerminalCopyMode::default(),
                ))
                .id();
            Self {
                app,
                clock,
                terminal,
                process_id,
            }
        }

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

        fn send(&mut self, event: TermMouseEvent) -> Vec<ClientMessage> {
            self.app.world_mut().trigger(UiEvent {
                page: self.terminal,
                payload: event,
            });
            self.app
                .world_mut()
                .resource_mut::<Messages<ServiceRequest>>()
                .drain()
                .map(|request| request.0)
                .collect()
        }

        fn copy_mode_active(&self) -> bool {
            self.app
                .world()
                .get::<TerminalCopyMode>(self.terminal)
                .unwrap()
                .active
        }
    }

    #[test]
    fn drag_enters_visual_mode_on_first_motion_and_exits_on_release() {
        let mut test = MouseTest::new(ProcessId([1; 16]), false);
        let process_id = test.process_id;

        let down_messages = test.send(MouseTest::event(0, 2, 3, true, false));
        assert!(matches!(
            down_messages.as_slice(),
            [ClientMessage::SetSelection {
                process_id: pid,
                range: None,
            }] if *pid == process_id
        ));
        assert!(!test.copy_mode_active());

        ClockOps(&test.clock).advance(Duration::from_millis(10));
        let drag_messages = test.send(MouseTest::event(0, 5, 3, true, true));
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
        assert!(test.copy_mode_active());

        ClockOps(&test.clock).advance(Duration::from_millis(10));
        let release_messages = test.send(MouseTest::event(0, 5, 3, false, false));
        assert!(matches!(
            release_messages.as_slice(),
            [ClientMessage::ExitCopyMode { process_id: pid }] if *pid == process_id
        ));
        assert!(!test.copy_mode_active());
    }

    #[test]
    fn single_click_never_enters_visual_mode() {
        let mut test = MouseTest::new(ProcessId([2; 16]), false);
        let process_id = test.process_id;

        let down_messages = test.send(MouseTest::event(0, 2, 3, true, false));
        assert!(matches!(
            down_messages.as_slice(),
            [ClientMessage::SetSelection {
                process_id: pid,
                range: None,
            }] if *pid == process_id
        ));

        ClockOps(&test.clock).advance(Duration::from_millis(20));
        let release_messages = test.send(MouseTest::event(0, 2, 3, false, false));
        assert!(release_messages.is_empty());
        assert!(!test.copy_mode_active());
    }

    #[test]
    fn captured_mouse_without_shift_still_forwards_drag_motion() {
        let mut test = MouseTest::new(ProcessId([3; 16]), true);
        let process_id = test.process_id;
        let expected = b"\x1b[<32;5;6M".to_vec();
        let messages = test.send(MouseTest::event(0, 4, 5, true, true));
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
        let mut test = MouseTest::new(ProcessId([4; 16]), false);
        assert!(test.send(MouseTest::event(3, 9, 4, true, true)).is_empty());
    }

    #[test]
    fn hover_motion_with_app_capture_is_forwarded() {
        let mut test = MouseTest::new(ProcessId([5; 16]), true);
        let process_id = test.process_id;
        let expected = b"\x1b[<35;10;5M".to_vec();
        let messages = test.send(MouseTest::event(3, 9, 4, true, true));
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
        let mut test = MouseTest::new(ProcessId([6; 16]), true);

        let mut down = MouseTest::event(0, 1, 1, true, false);
        down.modifiers = MOD_SHIFT;
        let _ = test.send(down);

        ClockOps(&test.clock).advance(Duration::from_millis(10));
        let mut drag = MouseTest::event(0, 5, 1, true, true);
        drag.modifiers = MOD_SHIFT;
        let _ = test.send(drag);
        assert!(test.copy_mode_active());

        ClockOps(&test.clock).advance(Duration::from_millis(10));
        let messages = test.send(MouseTest::event(0, 5, 1, false, false));
        assert!(!test.copy_mode_active());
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
