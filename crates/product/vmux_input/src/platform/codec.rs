#[cfg(any(target_os = "linux", test))]
use std::mem;

#[cfg(test)]
use bevy_input::keyboard::KeyCode;
use serde::{Deserialize, Serialize};
#[cfg(any(target_os = "linux", target_os = "windows", test))]
use vmux_api::input::KeyModifiers;

#[cfg(any(not(target_os = "linux"), test))]
pub(crate) const DEFAULT_DOUBLE_CLICK_MS: u32 = 500;
#[cfg(any(target_os = "linux", test))]
pub(crate) const LINUX_DEFAULT_DOUBLE_CLICK_MS: u32 = 400;
#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows", test))]
pub(crate) const MIN_DOUBLE_CLICK_MS: u32 = 100;
#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows", test))]
pub(crate) const MAX_DOUBLE_CLICK_MS: u32 = 2000;

#[cfg(target_os = "windows")]
pub(crate) const WIN32_VK_SHIFT: i32 = 0x10;
#[cfg(target_os = "windows")]
pub(crate) const WIN32_VK_CONTROL: i32 = 0x11;
#[cfg(target_os = "windows")]
pub(crate) const WIN32_VK_MENU: i32 = 0x12;
#[cfg(target_os = "windows")]
pub(crate) const WIN32_VK_LWIN: i32 = 0x5B;
#[cfg(target_os = "windows")]
pub(crate) const WIN32_VK_RWIN: i32 = 0x5C;

#[cfg(any(target_os = "linux", test))]
pub(crate) const X11_SHIFT_MASK: u32 = 1 << 0;
#[cfg(any(target_os = "linux", test))]
pub(crate) const X11_CONTROL_MASK: u32 = 1 << 2;
#[cfg(any(target_os = "linux", test))]
pub(crate) const X11_MOD1_MASK: u32 = 1 << 3;
#[cfg(any(target_os = "linux", test))]
pub(crate) const X11_MOD4_MASK: u32 = 1 << 6;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum InputDisplayBackend {
    #[default]
    Unknown,
    AppKit,
    Wayland,
    X11,
    Win32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputKeyboardLayout {
    pub layout: String,
    pub variant: Option<String>,
    pub options: Vec<String>,
    pub input_method: Option<String>,
    pub backend: InputDisplayBackend,
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows", test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ClampedDoubleClickMs(pub(crate) u32);

#[cfg(any(target_os = "windows", test))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Win32KeyStateSample {
    pub(crate) ctrl: i16,
    pub(crate) shift: i16,
    pub(crate) alt: i16,
    pub(crate) lwin: i16,
    pub(crate) rwin: i16,
}

#[cfg(any(target_os = "windows", test))]
impl From<Win32KeyStateSample> for KeyModifiers {
    fn from(sample: Win32KeyStateSample) -> Self {
        Self {
            ctrl: sample.ctrl < 0,
            shift: sample.shift < 0,
            alt: sample.alt < 0,
            super_key: sample.lwin < 0 || sample.rwin < 0,
        }
    }
}

#[cfg(any(target_os = "windows", test))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Win32KeyboardLayoutHandle(pub(crate) usize);

#[cfg(any(target_os = "windows", test))]
impl From<Win32KeyboardLayoutHandle> for InputKeyboardLayout {
    fn from(handle: Win32KeyboardLayoutHandle) -> Self {
        let lang_id = (handle.0 & 0xFFFF) as u16;
        let (layout, input_method) = match lang_id {
            0x0409 => ("us".to_string(), None),
            0x0809 => ("gb".to_string(), None),
            0x0407 => ("de".to_string(), None),
            0x040C => ("fr".to_string(), None),
            0x040A | 0x080A => ("es".to_string(), None),
            0x0410 => ("it".to_string(), None),
            0x0416 | 0x0816 => ("pt".to_string(), None),
            0x0419 => ("ru".to_string(), None),
            0x0411 => ("jp".to_string(), Some("ms-ime".to_string())),
            0x0412 => ("kr".to_string(), Some("ms-ime".to_string())),
            0x0804 => ("cn".to_string(), Some("ms-ime".to_string())),
            0x0404 => ("tw".to_string(), Some("ms-ime".to_string())),
            0 => ("us".to_string(), None),
            other => (format!("lcid-{other:04x}"), None),
        };
        Self {
            layout,
            variant: None,
            options: Vec::new(),
            input_method,
            backend: InputDisplayBackend::Win32,
        }
    }
}

#[cfg(any(target_os = "windows", test))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Win32DoubleClickTime(pub(crate) u32);

#[cfg(any(target_os = "windows", test))]
impl From<Win32DoubleClickTime> for ClampedDoubleClickMs {
    fn from(raw: Win32DoubleClickTime) -> Self {
        if raw.0 == 0 {
            return Self(DEFAULT_DOUBLE_CLICK_MS);
        }
        Self(raw.0.clamp(MIN_DOUBLE_CLICK_MS, MAX_DOUBLE_CLICK_MS))
    }
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Win32VirtualKeyCode(pub(crate) u16);

#[cfg(test)]
impl From<Win32VirtualKeyCode> for Option<KeyCode> {
    fn from(code: Win32VirtualKeyCode) -> Self {
        Some(match code.0 {
            0x08 => KeyCode::Backspace,
            0x09 => KeyCode::Tab,
            0x0D => KeyCode::Enter,
            0x1B => KeyCode::Escape,
            0x20 => KeyCode::Space,
            0x21 => KeyCode::PageUp,
            0x22 => KeyCode::PageDown,
            0x23 => KeyCode::End,
            0x24 => KeyCode::Home,
            0x25 => KeyCode::ArrowLeft,
            0x26 => KeyCode::ArrowUp,
            0x27 => KeyCode::ArrowRight,
            0x28 => KeyCode::ArrowDown,
            0x2D => KeyCode::Insert,
            0x2E => KeyCode::Delete,
            0x30 => KeyCode::Digit0,
            0x31 => KeyCode::Digit1,
            0x32 => KeyCode::Digit2,
            0x33 => KeyCode::Digit3,
            0x34 => KeyCode::Digit4,
            0x35 => KeyCode::Digit5,
            0x36 => KeyCode::Digit6,
            0x37 => KeyCode::Digit7,
            0x38 => KeyCode::Digit8,
            0x39 => KeyCode::Digit9,
            0x41 => KeyCode::KeyA,
            0x42 => KeyCode::KeyB,
            0x43 => KeyCode::KeyC,
            0x44 => KeyCode::KeyD,
            0x45 => KeyCode::KeyE,
            0x46 => KeyCode::KeyF,
            0x47 => KeyCode::KeyG,
            0x48 => KeyCode::KeyH,
            0x49 => KeyCode::KeyI,
            0x4A => KeyCode::KeyJ,
            0x4B => KeyCode::KeyK,
            0x4C => KeyCode::KeyL,
            0x4D => KeyCode::KeyM,
            0x4E => KeyCode::KeyN,
            0x4F => KeyCode::KeyO,
            0x50 => KeyCode::KeyP,
            0x51 => KeyCode::KeyQ,
            0x52 => KeyCode::KeyR,
            0x53 => KeyCode::KeyS,
            0x54 => KeyCode::KeyT,
            0x55 => KeyCode::KeyU,
            0x56 => KeyCode::KeyV,
            0x57 => KeyCode::KeyW,
            0x58 => KeyCode::KeyX,
            0x59 => KeyCode::KeyY,
            0x5A => KeyCode::KeyZ,
            0x70 => KeyCode::F1,
            0x71 => KeyCode::F2,
            0x72 => KeyCode::F3,
            0x73 => KeyCode::F4,
            0x74 => KeyCode::F5,
            0x75 => KeyCode::F6,
            0x76 => KeyCode::F7,
            0x77 => KeyCode::F8,
            0x78 => KeyCode::F9,
            0x79 => KeyCode::F10,
            0x7A => KeyCode::F11,
            0x7B => KeyCode::F12,
            0xBA => KeyCode::Semicolon,
            0xBB => KeyCode::Equal,
            0xBC => KeyCode::Comma,
            0xBD => KeyCode::Minus,
            0xBE => KeyCode::Period,
            0xBF => KeyCode::Slash,
            0xC0 => KeyCode::Backquote,
            0xDB => KeyCode::BracketLeft,
            0xDC => KeyCode::Backslash,
            0xDD => KeyCode::BracketRight,
            0xDE => KeyCode::Quote,
            _ => return None,
        })
    }
}

#[cfg(any(target_os = "linux", test))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LinuxInputEnv {
    pub(crate) wayland_display: Option<String>,
    pub(crate) display: Option<String>,
    pub(crate) xdg_session_type: Option<String>,
    pub(crate) xkb_default_layout: Option<String>,
    pub(crate) xkb_default_variant: Option<String>,
    pub(crate) xkb_default_options: Option<String>,
    pub(crate) gtk_im_module: Option<String>,
    pub(crate) qt_im_module: Option<String>,
    pub(crate) xmodifiers: Option<String>,
    pub(crate) lang: Option<String>,
}

#[cfg(any(target_os = "linux", test))]
impl From<&LinuxInputEnv> for InputKeyboardLayout {
    fn from(env: &LinuxInputEnv) -> Self {
        let session = env
            .xdg_session_type
            .as_deref()
            .map(str::trim)
            .unwrap_or_default();
        let has_wayland = env
            .wayland_display
            .as_deref()
            .is_some_and(|value| !value.trim().is_empty());
        let has_x11 = env
            .display
            .as_deref()
            .is_some_and(|value| !value.trim().is_empty());
        let backend = if session.eq_ignore_ascii_case("wayland") || has_wayland {
            InputDisplayBackend::Wayland
        } else if session.eq_ignore_ascii_case("x11") || has_x11 {
            InputDisplayBackend::X11
        } else {
            InputDisplayBackend::Unknown
        };

        let layout = env
            .xkb_default_layout
            .as_deref()
            .and_then(|raw| {
                raw.split(',')
                    .map(str::trim)
                    .find(|entry| !entry.is_empty())
                    .map(str::to_ascii_lowercase)
            })
            .or_else(|| {
                let locale = env.lang.as_deref()?.trim();
                let base = locale.split(['.', '@']).next().unwrap_or_default();
                let region = base.split('_').nth(1).unwrap_or(base);
                let normalized = region.trim().to_ascii_lowercase();
                (!normalized.is_empty() && normalized != "c" && normalized != "posix")
                    .then_some(normalized)
            })
            .unwrap_or_else(|| "us".to_string());

        let variant = env.xkb_default_variant.as_deref().and_then(|raw| {
            raw.split(',')
                .map(str::trim)
                .find(|entry| !entry.is_empty())
                .map(ToOwned::to_owned)
        });

        let mut options = Vec::new();
        if let Some(raw) = env.xkb_default_options.as_deref() {
            for option in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                if !options.iter().any(|existing| existing == option) {
                    options.push(option.to_string());
                }
            }
        }

        let input_method = env
            .gtk_im_module
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned)
            .or_else(|| {
                env.qt_im_module
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(ToOwned::to_owned)
            })
            .or_else(|| {
                let raw = env.xmodifiers.as_deref()?;
                for token in raw.split_whitespace() {
                    if let Some(im) = token.strip_prefix("@im=") {
                        let cleaned = im.trim();
                        if !cleaned.is_empty() && cleaned != "none" {
                            return Some(cleaned.to_string());
                        }
                    }
                }
                None
            });

        Self {
            layout,
            variant,
            options,
            input_method,
            backend,
        }
    }
}

#[cfg(any(target_os = "linux", test))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LinuxModifierMask {
    pub(crate) raw_state: u32,
    pub(crate) xkb_options: Vec<String>,
}

#[cfg(any(target_os = "linux", test))]
impl From<&LinuxModifierMask> for KeyModifiers {
    fn from(mask: &LinuxModifierMask) -> Self {
        let mut alt = (mask.raw_state & X11_MOD1_MASK) != 0;
        let mut super_key = (mask.raw_state & X11_MOD4_MASK) != 0;
        let swap_alt_win = mask
            .xkb_options
            .iter()
            .any(|opt| opt == "altwin:swap_lalt_lwin" || opt == "altwin:swap_alt_win");
        if swap_alt_win {
            mem::swap(&mut alt, &mut super_key);
        }
        Self {
            ctrl: (mask.raw_state & X11_CONTROL_MASK) != 0,
            shift: (mask.raw_state & X11_SHIFT_MASK) != 0,
            alt,
            super_key,
        }
    }
}

#[cfg(any(target_os = "linux", test))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LinuxDoubleClickEnv(pub(crate) Option<String>);

#[cfg(any(target_os = "linux", test))]
impl From<&LinuxDoubleClickEnv> for ClampedDoubleClickMs {
    fn from(env: &LinuxDoubleClickEnv) -> Self {
        let Some(raw) = env.0.as_deref().map(str::trim) else {
            return Self(LINUX_DEFAULT_DOUBLE_CLICK_MS);
        };
        let Ok(ms) = raw.parse::<u32>() else {
            return Self(LINUX_DEFAULT_DOUBLE_CLICK_MS);
        };
        if ms == 0 {
            return Self(LINUX_DEFAULT_DOUBLE_CLICK_MS);
        }
        Self(ms.clamp(MIN_DOUBLE_CLICK_MS, MAX_DOUBLE_CLICK_MS))
    }
}

#[cfg(any(target_os = "macos", test))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct MacosDoubleClickSeconds(pub(crate) f64);

#[cfg(any(target_os = "macos", test))]
impl From<MacosDoubleClickSeconds> for ClampedDoubleClickMs {
    fn from(seconds: MacosDoubleClickSeconds) -> Self {
        if !seconds.0.is_finite() || seconds.0 <= 0.0 {
            return Self(DEFAULT_DOUBLE_CLICK_MS);
        }
        let ms = (seconds.0 * 1000.0).round() as u32;
        Self(ms.clamp(MIN_DOUBLE_CLICK_MS, MAX_DOUBLE_CLICK_MS))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn win32_key_state_decodes_high_bit_and_ignores_toggle_bit() {
        let modifiers = KeyModifiers::from(Win32KeyStateSample {
            ctrl: -32768,
            shift: 1,
            alt: -32767,
            lwin: 0,
            rwin: -32768,
        });
        assert!(modifiers.ctrl);
        assert!(!modifiers.shift);
        assert!(modifiers.alt);
        assert!(modifiers.super_key);
    }

    #[test]
    fn win32_keyboard_layout_maps_lcids_and_ime_presence() {
        let us = InputKeyboardLayout::from(Win32KeyboardLayoutHandle(0x0409_0409));
        assert_eq!(us.layout, "us");
        assert_eq!(us.input_method, None);
        assert_eq!(us.backend, InputDisplayBackend::Win32);

        let jp = InputKeyboardLayout::from(Win32KeyboardLayoutHandle(0xE001_0411));
        assert_eq!(jp.layout, "jp");
        assert_eq!(jp.input_method.as_deref(), Some("ms-ime"));

        let custom = InputKeyboardLayout::from(Win32KeyboardLayoutHandle(0x0000_0415));
        assert_eq!(custom.layout, "lcid-0415");
    }

    #[test]
    fn win32_double_click_time_clamps_and_handles_zero() {
        assert_eq!(
            ClampedDoubleClickMs::from(Win32DoubleClickTime(0)).0,
            DEFAULT_DOUBLE_CLICK_MS
        );
        assert_eq!(
            ClampedDoubleClickMs::from(Win32DoubleClickTime(50)).0,
            MIN_DOUBLE_CLICK_MS
        );
        assert_eq!(
            ClampedDoubleClickMs::from(Win32DoubleClickTime(5000)).0,
            MAX_DOUBLE_CLICK_MS
        );
        assert_eq!(ClampedDoubleClickMs::from(Win32DoubleClickTime(380)).0, 380);
    }

    #[test]
    fn win32_virtual_key_codes_map_to_bevy_key_codes() {
        assert_eq!(
            Option::<KeyCode>::from(Win32VirtualKeyCode(0x41)),
            Some(KeyCode::KeyA)
        );
        assert_eq!(
            Option::<KeyCode>::from(Win32VirtualKeyCode(0x1B)),
            Some(KeyCode::Escape)
        );
        assert_eq!(
            Option::<KeyCode>::from(Win32VirtualKeyCode(0x70)),
            Some(KeyCode::F1)
        );
        assert_eq!(Option::<KeyCode>::from(Win32VirtualKeyCode(0xFFFF)), None);
    }

    #[test]
    fn linux_env_resolves_wayland_xkb_and_ime() {
        let env = LinuxInputEnv {
            wayland_display: Some("wayland-0".to_string()),
            display: Some(":0".to_string()),
            xdg_session_type: Some("wayland".to_string()),
            xkb_default_layout: Some("us,de".to_string()),
            xkb_default_variant: Some("colemak,".to_string()),
            xkb_default_options: Some(
                "ctrl:nocaps, altwin:swap_lalt_lwin, ctrl:nocaps".to_string(),
            ),
            gtk_im_module: None,
            qt_im_module: None,
            xmodifiers: Some("@im=fcitx".to_string()),
            lang: Some("en_US.UTF-8".to_string()),
        };
        let resolved = InputKeyboardLayout::from(&env);
        assert_eq!(resolved.backend, InputDisplayBackend::Wayland);
        assert_eq!(resolved.layout, "us");
        assert_eq!(resolved.variant.as_deref(), Some("colemak"));
        assert_eq!(
            resolved.options,
            vec![
                "ctrl:nocaps".to_string(),
                "altwin:swap_lalt_lwin".to_string()
            ]
        );
        assert_eq!(resolved.input_method.as_deref(), Some("fcitx"));
    }

    #[test]
    fn linux_env_falls_back_to_x11_and_locale_layout() {
        let env = LinuxInputEnv {
            display: Some(":1".to_string()),
            lang: Some("ja_JP.UTF-8".to_string()),
            gtk_im_module: Some("ibus".to_string()),
            ..Default::default()
        };
        let resolved = InputKeyboardLayout::from(&env);
        assert_eq!(resolved.backend, InputDisplayBackend::X11);
        assert_eq!(resolved.layout, "jp");
        assert_eq!(resolved.input_method.as_deref(), Some("ibus"));
    }

    #[test]
    fn linux_modifier_mask_applies_xkb_altwin_swap() {
        let normal = KeyModifiers::from(&LinuxModifierMask {
            raw_state: X11_CONTROL_MASK | X11_MOD1_MASK,
            xkb_options: Vec::new(),
        });
        assert!(normal.ctrl && normal.alt && !normal.super_key);

        let swapped = KeyModifiers::from(&LinuxModifierMask {
            raw_state: X11_MOD1_MASK,
            xkb_options: vec!["altwin:swap_lalt_lwin".to_string()],
        });
        assert!(!swapped.alt && swapped.super_key);
    }

    #[test]
    fn linux_and_macos_double_click_times_clamp_properly() {
        assert_eq!(
            ClampedDoubleClickMs::from(&LinuxDoubleClickEnv(None)).0,
            LINUX_DEFAULT_DOUBLE_CLICK_MS
        );
        assert_eq!(
            ClampedDoubleClickMs::from(&LinuxDoubleClickEnv(Some("650".to_string()))).0,
            650
        );
        assert_eq!(
            ClampedDoubleClickMs::from(&LinuxDoubleClickEnv(Some("invalid".to_string()))).0,
            LINUX_DEFAULT_DOUBLE_CLICK_MS
        );
        assert_eq!(
            ClampedDoubleClickMs::from(MacosDoubleClickSeconds(0.5)).0,
            500
        );
        assert_eq!(
            ClampedDoubleClickMs::from(MacosDoubleClickSeconds(f64::NAN)).0,
            DEFAULT_DOUBLE_CLICK_MS
        );
    }
}
