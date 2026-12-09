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

pub struct PointerStateMut<'a>(pub &'a mut PointerState);

impl PointerStateMut<'_> {
    pub fn update(&mut self, input: PointerInput) -> PointerUpdated {
        let before = self.0.buttons;
        self.0.cancelled = input.cancelled;
        let previous_position = self.0.position_px;
        if input.cancelled {
            self.0.position_px = None;
            self.0.motion_sequence = 0;
            self.0.modifiers = None;
            self.0.press_sequence = 0;
            self.0.press_position_px = None;
            self.0.press_modifiers = None;
        }
        if !input.cancelled
            && let Some(position) = input.position_px
        {
            self.0.position_px = Some(position);
        }
        self.0.buttons = if input.cancelled {
            NativeMouseButtons::default()
        } else {
            input.buttons
        };
        self.0.sequence = self.0.sequence.wrapping_add(1).max(1);
        if !input.cancelled && input.modifiers.is_some() {
            self.0.modifiers = input.modifiers;
        }
        if (self.0.buttons.left && !before.left)
            || (self.0.buttons.right && !before.right)
            || (self.0.buttons.middle && !before.middle)
        {
            self.0.press_sequence = self.0.sequence;
            self.0.press_position_px = self.0.position_px;
            self.0.press_modifiers = self.0.modifiers;
        }
        if input.motion && !input.cancelled {
            self.0.motion_sequence = self.0.sequence;
        }
        PointerUpdated {
            native_token: input.native_token,
            window: input.window,
            position_px: if input.cancelled {
                previous_position
            } else {
                self.0.position_px
            },
            buttons: self.0.buttons,
            previous_buttons: before,
            sequence: self.0.sequence,
            motion: input.motion,
            cancelled: input.cancelled,
            capture_owner: None,
            modifiers: self.0.modifiers,
            press_sequence: self.0.press_sequence,
            press_position_px: self.0.press_position_px,
            press_modifiers: self.0.press_modifiers,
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

pub struct PointerCaptureRef<'a>(pub &'a PointerCapture);

impl PointerCaptureRef<'_> {
    pub fn suppresses(&self, sequence: u64) -> bool {
        self.0.suppressed.contains(&sequence)
    }

    pub fn routed(&self, sequence: u64) -> bool {
        self.0.routed.contains(&sequence)
    }

    pub fn consumes(&self, token: u64) -> bool {
        token != 0 && self.0.consumed.contains(&token)
    }

    pub fn owner(&self) -> Option<Entity> {
        self.0.owner
    }
}

pub struct PointerCaptureMut<'a>(pub &'a mut PointerCapture);

impl PointerCaptureMut<'_> {
    pub fn suppress(&mut self, sequence: u64) {
        self.0.suppressed.push(sequence);
    }

    pub fn suppresses(&self, sequence: u64) -> bool {
        self.0.suppressed.contains(&sequence)
    }

    pub fn route(&mut self, sequence: u64) {
        self.0.routed.push(sequence);
    }

    pub fn routed(&self, sequence: u64) -> bool {
        self.0.routed.contains(&sequence)
    }

    pub fn consume(&mut self, token: u64) {
        if token != 0 {
            self.0.consumed.push(token);
        }
    }

    pub fn consumes(&self, token: u64) -> bool {
        token != 0 && self.0.consumed.contains(&token)
    }

    pub fn owner(&self) -> Option<Entity> {
        self.0.owner
    }

    pub fn claim(&mut self, owner: Entity, button: MouseButton) {
        if self.0.owner != Some(owner) {
            self.clear();
        }
        self.0.owner = Some(owner);
        self.set_button(button, true);
    }

    pub fn release(&mut self, button: MouseButton) {
        self.set_button(button, false);
        if !self.0.buttons.left && !self.0.buttons.right && !self.0.buttons.middle {
            self.0.owner = None;
        }
    }

    pub fn clear(&mut self) {
        self.0.owner = None;
        self.0.buttons = NativeMouseButtons::default();
    }

    fn set_button(&mut self, button: MouseButton, pressed: bool) {
        match button {
            MouseButton::Left => self.0.buttons.left = pressed,
            MouseButton::Right => self.0.buttons.right = pressed,
            MouseButton::Middle => self.0.buttons.middle = pressed,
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
