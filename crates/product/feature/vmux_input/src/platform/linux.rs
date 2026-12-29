use std::env;
use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void};
use std::mem::transmute;
use std::ptr::null;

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
    ClampedDoubleClickMs, InputKeyboardLayout, LinuxDoubleClickEnv, LinuxInputEnv,
    LinuxModifierMask,
};
use crate::keyboard::{
    KeyboardEffect, KeyboardInitializeSet, KeyboardPress, KeyboardPublishSet, KeyboardRouteSet,
    KeyboardStream, KeyboardSuppression,
};
use crate::{InputEnvironment, NativeKey, NativeKeyInput};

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

#[derive(Clone, Copy)]
struct X11ModifierQuery(Option<u32>);

impl From<&LinuxInputEnv> for X11ModifierQuery {
    fn from(env: &LinuxInputEnv) -> Self {
        if env.display.as_deref().is_none_or(str::is_empty) {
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

struct LinuxEnvSnapshot {
    input: LinuxInputEnv,
    double_click_time: Option<String>,
}

impl Default for LinuxEnvSnapshot {
    fn default() -> Self {
        let mut input = LinuxInputEnv::default();
        let mut lc_all = None;
        let mut lang = None;
        let mut double_click_time = None;
        for (key, value) in env::vars() {
            match key.as_str() {
                "WAYLAND_DISPLAY" => input.wayland_display = Some(value),
                "DISPLAY" => input.display = Some(value),
                "XDG_SESSION_TYPE" => input.xdg_session_type = Some(value),
                "XKB_DEFAULT_LAYOUT" => input.xkb_default_layout = Some(value),
                "XKB_DEFAULT_VARIANT" => input.xkb_default_variant = Some(value),
                "XKB_DEFAULT_OPTIONS" => input.xkb_default_options = Some(value),
                "GTK_IM_MODULE" => input.gtk_im_module = Some(value),
                "QT_IM_MODULE" => input.qt_im_module = Some(value),
                "XMODIFIERS" => input.xmodifiers = Some(value),
                "LC_ALL" => lc_all = Some(value),
                "LANG" => lang = Some(value),
                "GTK_DOUBLE_CLICK_TIME" => double_click_time = Some(value),
                _ => {}
            }
        }
        input.lang = lc_all.filter(|value| !value.is_empty()).or(lang);
        Self {
            input,
            double_click_time,
        }
    }
}

#[derive(Clone, Copy)]
struct LinuxCurrentModifiers(KeyModifiers);

impl From<&LinuxEnvSnapshot> for LinuxCurrentModifiers {
    fn from(snapshot: &LinuxEnvSnapshot) -> Self {
        let Some(raw_state) = X11ModifierQuery::from(&snapshot.input).0 else {
            return Self(KeyModifiers::default());
        };
        let layout = InputKeyboardLayout::from(&snapshot.input);
        Self(KeyModifiers::from(&LinuxModifierMask {
            raw_state,
            xkb_options: layout.options,
        }))
    }
}

impl From<()> for InputEnvironment {
    fn from((): ()) -> Self {
        let snapshot = LinuxEnvSnapshot::default();
        let modifiers = LinuxCurrentModifiers::from(&snapshot).0;
        let layout = InputKeyboardLayout::from(&snapshot.input);
        let env = LinuxDoubleClickEnv(snapshot.double_click_time);
        Self {
            layout,
            double_click_interval_ms: ClampedDoubleClickMs::from(&env).0,
            primary_modifier_is_super: false,
            modifiers,
        }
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
    mut raw_keys: PopulatedMessageReader<KeyboardInput>,
    clock: Option<Res<Clock>>,
    mut presses: MessageWriter<KeyboardPress>,
) {
    let Some(hint) = state.hint.clone() else {
        raw_keys.clear();
        return;
    };
    let modifiers = LinuxCurrentModifiers::from(&LinuxEnvSnapshot::default()).0;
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

fn apply(
    mut state: ResMut<LinuxKeyboardBridge>,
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
    mut state: ResMut<LinuxKeyboardBridge>,
    mut hints: PopulatedMessageReader<KeyboardSuppression>,
) {
    for hint in hints.read() {
        state.hint = Some(hint.clone());
    }
}
