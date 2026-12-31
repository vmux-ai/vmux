use crate::channel::wire::KeyModifiers;
pub use crate::component::{BypassKeymap, CommandCaller};
use bevy_ecs::prelude::{Component, Entity, Message, SystemSet};
use bevy_input::keyboard::KeyCode;
use bevy_input::mouse::MouseButton;
use bevy_math::Vec2;
use std::time::Instant;

#[derive(Component, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyboardContext {
    pub page_owns_escape: bool,
    pub text_entry_owns_keys: bool,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NativeKey {
    pub key: KeyCode,
    pub modifiers: KeyModifiers,
}

#[derive(Component)]
pub struct ConsumesNativeKey;

#[derive(Component)]
pub struct PassesNativeKey;

#[derive(Component)]
pub struct NativeKeyCapture;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct KeyCaptureSet;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CaptureFocus {
    pub focused: bool,
    pub released: bool,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CloseViewRequest {
    pub target: Entity,
}

#[derive(Message, Clone, Debug)]
pub struct NativeKeyInput {
    pub key: Option<KeyCode>,
    pub native_code: u16,
    pub text: String,
    pub modifiers: KeyModifiers,
    pub repeat: bool,
    pub captured: bool,
    pub claim: Option<Entity>,
    pub pressed_at_ms: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PointerButtons {
    pub left: bool,
    pub right: bool,
    pub middle: bool,
}

#[derive(Component, Clone, Copy, Debug, Default)]
pub struct PointerState {
    pub cancelled: bool,
    pub position_px: Option<Vec2>,
    pub buttons: PointerButtons,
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
            PointerButtons::default()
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PointerClaim {
    pub owner: Option<Entity>,
    pub buttons: PointerButtons,
}

impl From<(PointerClaim, Entity, MouseButton)> for PointerClaim {
    fn from((mut claim, owner, button): (PointerClaim, Entity, MouseButton)) -> Self {
        if claim.owner != Some(owner) {
            claim = Self::default();
        }
        claim.owner = Some(owner);
        match button {
            MouseButton::Left => claim.buttons.left = true,
            MouseButton::Right => claim.buttons.right = true,
            MouseButton::Middle => claim.buttons.middle = true,
            _ => {}
        }
        claim
    }
}

impl From<(PointerClaim, MouseButton)> for PointerClaim {
    fn from((mut claim, button): (PointerClaim, MouseButton)) -> Self {
        match button {
            MouseButton::Left => claim.buttons.left = false,
            MouseButton::Right => claim.buttons.right = false,
            MouseButton::Middle => claim.buttons.middle = false,
            _ => {}
        }
        if !claim.buttons.left && !claim.buttons.right && !claim.buttons.middle {
            claim.owner = None;
        }
        claim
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
    pub buttons: PointerButtons,
    pub motion: bool,
    pub cancelled: bool,
    pub modifiers: Option<KeyModifiers>,
}

impl From<(Entity, Vec2, PointerButtons, bool)> for PointerInput {
    fn from((window, position_px, buttons, motion): (Entity, Vec2, PointerButtons, bool)) -> Self {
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
}

impl From<(Entity, PointerButtons)> for PointerInput {
    fn from((window, buttons): (Entity, PointerButtons)) -> Self {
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
}

impl From<Entity> for PointerInput {
    fn from(window: Entity) -> Self {
        Self {
            cancelled: true,
            ..Self::from((window, PointerButtons::default()))
        }
    }
}

#[derive(Message, Clone, Copy, Debug)]
pub struct PointerUpdated {
    pub native_token: u64,
    pub capture_owner: Option<Entity>,
    pub window: Entity,
    pub position_px: Option<Vec2>,
    pub buttons: PointerButtons,
    pub previous_buttons: PointerButtons,
    pub sequence: u64,
    pub motion: bool,
    pub cancelled: bool,
    pub modifiers: Option<KeyModifiers>,
    pub press_sequence: u64,
    pub press_position_px: Option<Vec2>,
    pub press_modifiers: Option<KeyModifiers>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WheelPhase {
    Begin,
    Changed,
    End,
    Cancel,
    Momentum,
    Unsupported,
}

#[derive(Message, Clone, Copy)]
pub struct NativeWheelInput {
    pub window: Option<Entity>,
    pub position: Vec2,
    pub delta: Vec2,
    pub phase: WheelPhase,
    pub at: Instant,
    pub has_native_event: bool,
    pub precise: bool,
    pub modifiers: KeyModifiers,
}
