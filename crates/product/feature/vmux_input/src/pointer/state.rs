use bevy::prelude::*;
use bevy_cef::core::prelude::NativeMouseButtons;
use vmux_api::input::KeyModifiers;

#[derive(Component, Clone, Copy, Debug, Default)]
pub struct PointerState {
    pub cancelled: bool,
    pub position_px: Option<Vec2>,
    pub buttons: NativeMouseButtons,
    pub sequence: u64,
    pub motion_sequence: u64,
    pub modifiers: Option<KeyModifiers>,
    pub press_sequence: u64,
    pub press_position_px: Option<Vec2>,
    pub press_modifiers: Option<KeyModifiers>,
}

#[derive(Clone, Copy, Debug)]
pub struct PointerTransition {
    pub state: PointerState,
    pub updated: PointerUpdated,
}

impl From<(PointerState, PointerInput)> for PointerTransition {
    fn from((mut state, input): (PointerState, PointerInput)) -> Self {
        let before = state.buttons;
        state.cancelled = input.cancelled;
        let previous_position = state.position_px;
        if input.cancelled {
            state.position_px = None;
            state.motion_sequence = 0;
            state.modifiers = None;
            state.press_sequence = 0;
            state.press_position_px = None;
            state.press_modifiers = None;
        }
        if !input.cancelled
            && let Some(position) = input.position_px
        {
            state.position_px = Some(position);
        }
        state.buttons = if input.cancelled {
            NativeMouseButtons::default()
        } else {
            input.buttons
        };
        state.sequence = state.sequence.wrapping_add(1).max(1);
        if !input.cancelled && input.modifiers.is_some() {
            state.modifiers = input.modifiers;
        }
        if (state.buttons.left && !before.left)
            || (state.buttons.right && !before.right)
            || (state.buttons.middle && !before.middle)
        {
            state.press_sequence = state.sequence;
            state.press_position_px = state.position_px;
            state.press_modifiers = state.modifiers;
        }
        if input.motion && !input.cancelled {
            state.motion_sequence = state.sequence;
        }
        let updated = PointerUpdated {
            native_token: input.native_token,
            window: input.window,
            position_px: if input.cancelled {
                previous_position
            } else {
                state.position_px
            },
            buttons: state.buttons,
            previous_buttons: before,
            sequence: state.sequence,
            motion: input.motion,
            cancelled: input.cancelled,
            capture_owner: None,
            modifiers: state.modifiers,
            press_sequence: state.press_sequence,
            press_position_px: state.press_position_px,
            press_modifiers: state.press_modifiers,
        };
        Self { state, updated }
    }
}

#[derive(Component, Default)]
pub struct WindowGesture {
    pub live_resize: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PointerClaim {
    pub owner: Option<Entity>,
    pub buttons: NativeMouseButtons,
}

impl PointerClaim {
    pub fn claim(&mut self, owner: Entity, button: MouseButton) {
        if self.owner != Some(owner) {
            self.clear();
        }
        self.owner = Some(owner);
        self.set_button(button, true);
    }

    pub fn release(&mut self, button: MouseButton) {
        self.set_button(button, false);
        if !self.buttons.left && !self.buttons.right && !self.buttons.middle {
            self.owner = None;
        }
    }

    pub fn clear(&mut self) {
        self.owner = None;
        self.buttons = NativeMouseButtons::default();
    }

    fn set_button(&mut self, button: MouseButton, pressed: bool) {
        match button {
            MouseButton::Left => self.buttons.left = pressed,
            MouseButton::Right => self.buttons.right = pressed,
            MouseButton::Middle => self.buttons.middle = pressed,
            _ => {}
        }
    }
}

#[derive(Component, Clone, Debug, Default)]
pub struct PointerCapture {
    pub consumed: Vec<u64>,
    pub suppressed: Vec<u64>,
    pub routed: Vec<u64>,
    pub claim: PointerClaim,
}

#[derive(Message, Clone, Copy, Debug)]
pub struct PointerInput {
    pub native_token: u64,
    pub window: Entity,
    pub position_px: Option<Vec2>,
    pub buttons: NativeMouseButtons,
    pub motion: bool,
    pub cancelled: bool,
    pub modifiers: Option<KeyModifiers>,
}

impl PointerInput {
    pub fn sample(
        window: Entity,
        position_px: Vec2,
        buttons: NativeMouseButtons,
        motion: bool,
    ) -> Self {
        Self {
            native_token: 0,
            window,
            position_px: Some(position_px),
            buttons,
            motion,
            cancelled: false,
            modifiers: None,
        }
    }

    pub fn buttons(window: Entity, buttons: NativeMouseButtons) -> Self {
        Self {
            native_token: 0,
            window,
            position_px: None,
            buttons,
            motion: false,
            cancelled: false,
            modifiers: None,
        }
    }

    pub(super) fn cancel(window: Entity) -> Self {
        Self {
            cancelled: true,
            ..Self::buttons(window, NativeMouseButtons::default())
        }
    }
}

#[derive(Message, Clone, Copy, Debug)]
pub struct PointerUpdated {
    pub native_token: u64,
    pub capture_owner: Option<Entity>,
    pub window: Entity,
    pub position_px: Option<Vec2>,
    pub buttons: NativeMouseButtons,
    pub previous_buttons: NativeMouseButtons,
    pub sequence: u64,
    pub motion: bool,
    pub cancelled: bool,
    pub modifiers: Option<KeyModifiers>,
    pub press_sequence: u64,
    pub press_position_px: Option<Vec2>,
    pub press_modifiers: Option<KeyModifiers>,
}
