use bevy::prelude::*;
use bevy_cef_core::prelude::NativeMouseButtons;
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

impl PointerState {
    pub fn update(&mut self, input: PointerInput) -> PointerUpdated {
        let before = self.buttons;
        self.cancelled = input.cancelled;
        let previous_position = self.position_px;
        if input.cancelled {
            self.position_px = None;
            self.motion_sequence = 0;
            self.modifiers = None;
            self.press_sequence = 0;
            self.press_position_px = None;
            self.press_modifiers = None;
        }
        if !input.cancelled
            && let Some(position) = input.position_px
        {
            self.position_px = Some(position);
        }
        self.buttons = if input.cancelled {
            NativeMouseButtons::default()
        } else {
            input.buttons
        };
        self.sequence = self.sequence.wrapping_add(1).max(1);
        if !input.cancelled && input.modifiers.is_some() {
            self.modifiers = input.modifiers;
        }
        if (self.buttons.left && !before.left)
            || (self.buttons.right && !before.right)
            || (self.buttons.middle && !before.middle)
        {
            self.press_sequence = self.sequence;
            self.press_position_px = self.position_px;
            self.press_modifiers = self.modifiers;
        }
        if input.motion && !input.cancelled {
            self.motion_sequence = self.sequence;
        }
        PointerUpdated {
            native_token: input.native_token,
            window: input.window,
            position_px: if input.cancelled {
                previous_position
            } else {
                self.position_px
            },
            buttons: self.buttons,
            previous_buttons: before,
            sequence: self.sequence,
            motion: input.motion,
            cancelled: input.cancelled,
            capture_owner: None,
            modifiers: self.modifiers,
            press_sequence: self.press_sequence,
            press_position_px: self.press_position_px,
            press_modifiers: self.press_modifiers,
        }
    }
}

#[derive(Component, Default)]
pub struct WindowGesture {
    pub live_resize: bool,
}

#[derive(Component, Clone, Debug, Default)]
pub struct PointerCapture {
    pub(super) consumed: Vec<u64>,
    pub(super) suppressed: Vec<u64>,
    pub(super) routed: Vec<u64>,
    owner: Option<Entity>,
    buttons: NativeMouseButtons,
}

impl PointerCapture {
    pub fn suppress(&mut self, sequence: u64) {
        self.suppressed.push(sequence);
    }

    pub fn suppresses(&self, sequence: u64) -> bool {
        self.suppressed.contains(&sequence)
    }

    pub fn route(&mut self, sequence: u64) {
        self.routed.push(sequence);
    }

    pub fn routed(&self, sequence: u64) -> bool {
        self.routed.contains(&sequence)
    }

    pub fn consume(&mut self, token: u64) {
        if token != 0 {
            self.consumed.push(token);
        }
    }

    pub fn consumes(&self, token: u64) -> bool {
        token != 0 && self.consumed.contains(&token)
    }

    pub fn owner(&self) -> Option<Entity> {
        self.owner
    }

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
