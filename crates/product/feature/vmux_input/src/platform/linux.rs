use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void};
use std::mem::transmute;
use std::ptr::null;

use bevy::input::ButtonState;
use bevy::input::keyboard::KeyboardInput;
use bevy::prelude::{
    App, Entity, IntoScheduleConfigs, Last, MessageReader, MessageWriter, Plugin, PreUpdate, Query,
    Res, ResMut, Resource, Update, With,
};
use vmux_api::input::KeyModifiers;
use vmux_ecs::UnixMillis;
use vmux_ecs::time::Clock;

use super::InputPlatform;
use crate::keyboard::{
    KeyboardEffect, KeyboardInitializeSet, KeyboardPress, KeyboardPublishSet, KeyboardRouteSet,
    KeyboardStream, KeyboardSuppression,
};
use crate::platform_codec::{
    ClampedDoubleClickMs, InputKeyboardLayout, LinuxDoubleClickEnv, LinuxInputEnv,
    LinuxModifierMask,
};
use crate::{NativeKey, NativeKeyInput};

const RTLD_LAZY: c_int = 1;

type XOpenDisplayFn = unsafe extern "C" fn(*const c_char) -> *mut c_void;
type XCloseDisplayFn = unsafe extern "C" fn(*mut c_void) -> c_int;
type XDefaultRootWindowFn = unsafe extern "C" fn(*mut c_void) -> c_ulong;
type XQueryPointerFn = unsafe extern "C" fn(
    *mut c_void,
    c_ulong,
    *mut c_ulong,
    *mut c_ulong,
    *mut c_int,
    *mut c_int,
    *mut c_int,
    *mut c_int,
    *mut c_uint,
) -> c_int;

#[cfg_attr(target_env = "gnu", link(name = "dl"))]
unsafe extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlclose(handle: *mut c_void) -> c_int;
}

struct X11ModifierQuery(Option<u32>);

impl Default for X11ModifierQuery {
    fn default() -> Self {
        if std::env::var_os("DISPLAY").is_none_or(|value| value.is_empty()) {
            return Self(None);
        }
        let lib = unsafe { dlopen(c"libX11.so.6".as_ptr(), RTLD_LAZY) };
        if lib.is_null() {
            return Self(None);
        }
        let open_sym = unsafe { dlsym(lib, c"XOpenDisplay".as_ptr()) };
        let close_sym = unsafe { dlsym(lib, c"XCloseDisplay".as_ptr()) };
        let root_sym = unsafe { dlsym(lib, c"XDefaultRootWindow".as_ptr()) };
        let query_sym = unsafe { dlsym(lib, c"XQueryPointer".as_ptr()) };
        if open_sym.is_null() || close_sym.is_null() || root_sym.is_null() || query_sym.is_null() {
            unsafe { dlclose(lib) };
            return Self(None);
        }
        let open_display = unsafe { transmute::<*mut c_void, XOpenDisplayFn>(open_sym) };
        let close_display = unsafe { transmute::<*mut c_void, XCloseDisplayFn>(close_sym) };
        let default_root = unsafe { transmute::<*mut c_void, XDefaultRootWindowFn>(root_sym) };
        let query_pointer = unsafe { transmute::<*mut c_void, XQueryPointerFn>(query_sym) };

        let display = unsafe { open_display(null()) };
        if display.is_null() {
            unsafe { dlclose(lib) };
            return Self(None);
        }
        let root = unsafe { default_root(display) };
        let mut root_ret: c_ulong = 0;
        let mut child_ret: c_ulong = 0;
        let mut root_x: c_int = 0;
        let mut root_y: c_int = 0;
        let mut win_x: c_int = 0;
        let mut win_y: c_int = 0;
        let mut mask: c_uint = 0;
        let ok = unsafe {
            query_pointer(
                display,
                root,
                &mut root_ret,
                &mut child_ret,
                &mut root_x,
                &mut root_y,
                &mut win_x,
                &mut win_y,
                &mut mask,
            )
        };
        unsafe {
            close_display(display);
            dlclose(lib);
        }
        Self((ok != 0).then_some(mask))
    }
}

struct LinuxEnvSnapshot(LinuxInputEnv);

impl Default for LinuxEnvSnapshot {
    fn default() -> Self {
        Self(LinuxInputEnv {
            wayland_display: std::env::var("WAYLAND_DISPLAY").ok(),
            display: std::env::var("DISPLAY").ok(),
            xdg_session_type: std::env::var("XDG_SESSION_TYPE").ok(),
            xkb_default_layout: std::env::var("XKB_DEFAULT_LAYOUT").ok(),
            xkb_default_variant: std::env::var("XKB_DEFAULT_VARIANT").ok(),
            xkb_default_options: std::env::var("XKB_DEFAULT_OPTIONS").ok(),
            gtk_im_module: std::env::var("GTK_IM_MODULE").ok(),
            qt_im_module: std::env::var("QT_IM_MODULE").ok(),
            xmodifiers: std::env::var("XMODIFIERS").ok(),
            lang: std::env::var("LC_ALL")
                .ok()
                .filter(|v| !v.is_empty())
                .or_else(|| std::env::var("LANG").ok()),
        })
    }
}

pub(crate) struct Host;

impl InputPlatform for Host {
    fn current_modifiers() -> KeyModifiers {
        let Some(raw_state) = X11ModifierQuery::default().0 else {
            return KeyModifiers::default();
        };
        let layout = InputKeyboardLayout::from(&LinuxEnvSnapshot::default().0);
        KeyModifiers::from(&LinuxModifierMask {
            raw_state,
            xkb_options: layout.options,
        })
    }

    fn keyboard_layout() -> InputKeyboardLayout {
        InputKeyboardLayout::from(&LinuxEnvSnapshot::default().0)
    }

    fn double_click_interval_ms() -> u32 {
        let env = LinuxDoubleClickEnv(std::env::var("GTK_DOUBLE_CLICK_TIME").ok());
        ClampedDoubleClickMs::from(&env).0
    }

    fn primary_modifier_is_super() -> bool {
        false
    }
}

pub(crate) struct LinuxKeyboardPlugin;

impl Plugin for LinuxKeyboardPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<LinuxKeyboardBridge>()
            .add_message::<KeyboardInput>()
            .add_systems(PreUpdate, bridge.after(KeyboardInitializeSet))
            .add_systems(Update, (retire, apply).chain().after(KeyboardRouteSet))
            .add_systems(Last, publish.after(KeyboardPublishSet));
    }
}

#[derive(Resource, Default)]
struct LinuxKeyboardBridge {
    hint: Option<KeyboardSuppression>,
    next_token: u64,
    pending: Vec<(Entity, u64)>,
    forwarded: Vec<u64>,
}

fn bridge(
    mut state: ResMut<LinuxKeyboardBridge>,
    mut raw_keys: MessageReader<KeyboardInput>,
    clock: Option<Res<Clock>>,
    mut presses: MessageWriter<KeyboardPress>,
) {
    let Some(hint) = state.hint.clone() else {
        raw_keys.clear();
        return;
    };
    let modifiers = Host::current_modifiers();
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

fn retire(mut state: ResMut<LinuxKeyboardBridge>, streams: Query<Entity, With<KeyboardStream>>) {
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

fn apply(mut state: ResMut<LinuxKeyboardBridge>, mut effects: MessageReader<KeyboardEffect>) {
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

fn publish(mut state: ResMut<LinuxKeyboardBridge>, mut hints: MessageReader<KeyboardSuppression>) {
    for hint in hints.read() {
        state.hint = Some(hint.clone());
    }
}
