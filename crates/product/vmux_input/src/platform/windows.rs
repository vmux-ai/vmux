use bevy_app::prelude::{App, Last, Plugin, PreUpdate, Update};
use bevy_ecs::prelude::{
    Entity, IntoScheduleConfigs, MessageWriter, PopulatedMessageReader, Query, Res, ResMut,
    Resource, With,
};
use bevy_input::ButtonState;
use bevy_input::keyboard::KeyboardInput;
use vmux_api::input::KeyModifiers;
use vmux_ecs::UnixMillis;
use vmux_ecs::time::Clock;

use super::codec::{
    ClampedDoubleClickMs, InputKeyboardLayout, WIN32_VK_CONTROL, WIN32_VK_LWIN, WIN32_VK_MENU,
    WIN32_VK_RWIN, WIN32_VK_SHIFT, Win32DoubleClickTime, Win32KeyStateSample,
    Win32KeyboardLayoutHandle,
};
use crate::keyboard::{
    KeyboardEffect, KeyboardInitializeSet, KeyboardPress, KeyboardPublishSet, KeyboardRouteSet,
    KeyboardStream, KeyboardSuppression,
};
use crate::{InputEnvironment, NativeKey, NativeKeyInput};

#[link(name = "user32")]
unsafe extern "system" {
    fn GetKeyState(n_virt_key: i32) -> i16;
    fn GetKeyboardLayout(id_thread: u32) -> usize;
    fn GetDoubleClickTime() -> u32;
}

#[derive(Clone, Copy)]
struct WindowsCurrentModifiers(KeyModifiers);

impl From<()> for WindowsCurrentModifiers {
    fn from((): ()) -> Self {
        let sample = unsafe {
            Win32KeyStateSample {
                ctrl: GetKeyState(WIN32_VK_CONTROL),
                shift: GetKeyState(WIN32_VK_SHIFT),
                alt: GetKeyState(WIN32_VK_MENU),
                lwin: GetKeyState(WIN32_VK_LWIN),
                rwin: GetKeyState(WIN32_VK_RWIN),
            }
        };
        Self(KeyModifiers::from(sample))
    }
}

impl From<()> for InputEnvironment {
    fn from((): ()) -> Self {
        let handle = unsafe { GetKeyboardLayout(0) };
        let raw = unsafe { GetDoubleClickTime() };
        Self {
            layout: InputKeyboardLayout::from(Win32KeyboardLayoutHandle(handle)),
            double_click_interval_ms: ClampedDoubleClickMs::from(Win32DoubleClickTime(raw)).0,
            primary_modifier_is_super: false,
            modifiers: WindowsCurrentModifiers::from(()).0,
        }
    }
}

pub(crate) struct WindowsKeyboardPlugin;

impl Plugin for WindowsKeyboardPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<WindowsKeyboardBridge>()
            .add_message::<KeyboardInput>()
            .add_systems(PreUpdate, bridge.after(KeyboardInitializeSet))
            .add_systems(Update, (retire, apply).chain().after(KeyboardRouteSet))
            .add_systems(Last, publish.after(KeyboardPublishSet));
    }
}

#[derive(Resource, Default)]
struct WindowsKeyboardBridge {
    hint: Option<KeyboardSuppression>,
    next_token: u64,
    pending: Vec<(Entity, u64)>,
    forwarded: Vec<u64>,
}

fn bridge(
    mut state: ResMut<WindowsKeyboardBridge>,
    mut raw_keys: PopulatedMessageReader<KeyboardInput>,
    clock: Option<Res<Clock>>,
    mut presses: MessageWriter<KeyboardPress>,
) {
    let Some(hint) = state.hint.clone() else {
        raw_keys.clear();
        return;
    };
    let modifiers = WindowsCurrentModifiers::from(()).0;
    let observed_at = clock
        .as_deref()
        .map_or_else(|| Clock::real().now(), |clock| clock.now());
    for event in raw_keys.read() {
        let key_down = event.state == ButtonState::Pressed;
        let busy = !state.pending.is_empty() || !state.forwarded.is_empty();
        if !key_down && !busy {
            continue;
        }
        let combo = NativeKey {
            key: event.key_code,
            modifiers,
        };
        if key_down && !busy && !hint.all_keys && !hint.keys.contains(&combo) {
            continue;
        }
        if state.pending.len() + state.forwarded.len() >= 256 {
            state.pending.clear();
            state.forwarded.clear();
        }
        state.next_token = state.next_token.wrapping_add(1).max(1);
        let token = state.next_token;
        state.pending.push((hint.stream, token));
        presses.write(KeyboardPress {
            stream: hint.stream,
            token,
            key_down,
            window: Some(event.window),
            input: NativeKeyInput {
                key: Some(event.key_code),
                native_code: 0,
                text: event.text.as_deref().unwrap_or_default().to_string(),
                modifiers,
                repeat: event.repeat,
                captured: false,
                claim: None,
                pressed_at_ms: UnixMillis::now().0,
            },
            observed_at,
            overflowed: false,
        });
    }
}

fn retire(mut state: ResMut<WindowsKeyboardBridge>, streams: Query<Entity, With<KeyboardStream>>) {
    state
        .pending
        .retain(|(stream, _)| streams.contains(*stream));
    let alive = state
        .hint
        .as_ref()
        .is_some_and(|hint| streams.contains(hint.stream));
    if !alive {
        state.hint = None;
        state.forwarded.clear();
    }
}

fn apply(
    mut state: ResMut<WindowsKeyboardBridge>,
    mut effects: PopulatedMessageReader<KeyboardEffect>,
) {
    for effect in effects.read() {
        if let Some(index) = state
            .pending
            .iter()
            .position(|(stream, token)| *stream == effect.stream && *token == effect.token)
        {
            state.pending.swap_remove(index);
            if effect.forward {
                state.forwarded.push(effect.token);
            }
        }
    }
}

fn publish(
    mut state: ResMut<WindowsKeyboardBridge>,
    mut hints: PopulatedMessageReader<KeyboardSuppression>,
) {
    for hint in hints.read() {
        state.hint = Some(hint.clone());
    }
}
