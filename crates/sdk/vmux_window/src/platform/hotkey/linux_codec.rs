use serde::{Deserialize, Serialize};

use crate::hotkey::model::{HotkeyChord, HotkeyKey, HotkeyModifiers};

pub(crate) const X11_SHIFT_MASK: u32 = 1 << 0;
pub(crate) const X11_LOCK_MASK: u32 = 1 << 1;
pub(crate) const X11_CONTROL_MASK: u32 = 1 << 2;
pub(crate) const X11_MOD1_MASK: u32 = 1 << 3;
pub(crate) const X11_MOD2_MASK: u32 = 1 << 4;
pub(crate) const X11_MOD4_MASK: u32 = 1 << 6;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct X11ModifierMask(pub(crate) u32);

impl From<HotkeyModifiers> for X11ModifierMask {
    fn from(modifiers: HotkeyModifiers) -> Self {
        let mut mask = 0u32;
        if modifiers.shift {
            mask |= X11_SHIFT_MASK;
        }
        if modifiers.control {
            mask |= X11_CONTROL_MASK;
        }
        if modifiers.alt {
            mask |= X11_MOD1_MASK;
        }
        if modifiers.super_key {
            mask |= X11_MOD4_MASK;
        }
        Self(mask)
    }
}

impl From<X11ModifierMask> for HotkeyModifiers {
    fn from(mask: X11ModifierMask) -> Self {
        Self {
            shift: (mask.0 & X11_SHIFT_MASK) != 0,
            control: (mask.0 & X11_CONTROL_MASK) != 0,
            alt: (mask.0 & X11_MOD1_MASK) != 0,
            super_key: (mask.0 & X11_MOD4_MASK) != 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct X11LockMaskCombos(pub(crate) [u32; 4]);

impl From<u32> for X11LockMaskCombos {
    fn from(base: u32) -> Self {
        Self([
            base,
            base | X11_LOCK_MASK,
            base | X11_MOD2_MASK,
            base | X11_LOCK_MASK | X11_MOD2_MASK,
        ])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct X11Keysym(pub(crate) u32);

impl From<HotkeyKey> for X11Keysym {
    fn from(key: HotkeyKey) -> Self {
        let sym = match key {
            HotkeyKey::A => 0x0061,
            HotkeyKey::B => 0x0062,
            HotkeyKey::C => 0x0063,
            HotkeyKey::D => 0x0064,
            HotkeyKey::E => 0x0065,
            HotkeyKey::F => 0x0066,
            HotkeyKey::G => 0x0067,
            HotkeyKey::H => 0x0068,
            HotkeyKey::I => 0x0069,
            HotkeyKey::J => 0x006A,
            HotkeyKey::K => 0x006B,
            HotkeyKey::L => 0x006C,
            HotkeyKey::M => 0x006D,
            HotkeyKey::N => 0x006E,
            HotkeyKey::O => 0x006F,
            HotkeyKey::P => 0x0070,
            HotkeyKey::Q => 0x0071,
            HotkeyKey::R => 0x0072,
            HotkeyKey::S => 0x0073,
            HotkeyKey::T => 0x0074,
            HotkeyKey::U => 0x0075,
            HotkeyKey::V => 0x0076,
            HotkeyKey::W => 0x0077,
            HotkeyKey::X => 0x0078,
            HotkeyKey::Y => 0x0079,
            HotkeyKey::Z => 0x007A,
            HotkeyKey::Digit0 => 0x0030,
            HotkeyKey::Digit1 => 0x0031,
            HotkeyKey::Digit2 => 0x0032,
            HotkeyKey::Digit3 => 0x0033,
            HotkeyKey::Digit4 => 0x0034,
            HotkeyKey::Digit5 => 0x0035,
            HotkeyKey::Digit6 => 0x0036,
            HotkeyKey::Digit7 => 0x0037,
            HotkeyKey::Digit8 => 0x0038,
            HotkeyKey::Digit9 => 0x0039,
            HotkeyKey::F1 => 0xFFBE,
            HotkeyKey::F2 => 0xFFBF,
            HotkeyKey::F3 => 0xFFC0,
            HotkeyKey::F4 => 0xFFC1,
            HotkeyKey::F5 => 0xFFC2,
            HotkeyKey::F6 => 0xFFC3,
            HotkeyKey::F7 => 0xFFC4,
            HotkeyKey::F8 => 0xFFC5,
            HotkeyKey::F9 => 0xFFC6,
            HotkeyKey::F10 => 0xFFC7,
            HotkeyKey::F11 => 0xFFC8,
            HotkeyKey::F12 => 0xFFC9,
            HotkeyKey::Space => 0x0020,
            HotkeyKey::Enter => 0xFF0D,
            HotkeyKey::Escape => 0xFF1B,
            HotkeyKey::Tab => 0xFF09,
            HotkeyKey::Backspace => 0xFF08,
            HotkeyKey::Delete => 0xFFFF,
            HotkeyKey::Left => 0xFF51,
            HotkeyKey::Up => 0xFF52,
            HotkeyKey::Right => 0xFF53,
            HotkeyKey::Down => 0xFF54,
            HotkeyKey::Comma => 0x002C,
            HotkeyKey::Period => 0x002E,
            HotkeyKey::Slash => 0x002F,
            HotkeyKey::Semicolon => 0x003B,
            HotkeyKey::Minus => 0x002D,
            HotkeyKey::Equal => 0x003D,
            HotkeyKey::BracketLeft => 0x005B,
            HotkeyKey::BracketRight => 0x005D,
            HotkeyKey::Backslash => 0x005C,
            HotkeyKey::Grave => 0x0060,
        };
        Self(sym)
    }
}

impl TryFrom<X11Keysym> for HotkeyKey {
    type Error = String;

    fn try_from(sym: X11Keysym) -> Result<Self, Self::Error> {
        let key = match sym.0 {
            0x0061 | 0x0041 => Self::A,
            0x0062 | 0x0042 => Self::B,
            0x0063 | 0x0043 => Self::C,
            0x0064 | 0x0044 => Self::D,
            0x0065 | 0x0045 => Self::E,
            0x0066 | 0x0046 => Self::F,
            0x0067 | 0x0047 => Self::G,
            0x0068 | 0x0048 => Self::H,
            0x0069 | 0x0049 => Self::I,
            0x006A | 0x004A => Self::J,
            0x006B | 0x004B => Self::K,
            0x006C | 0x004C => Self::L,
            0x006D | 0x004D => Self::M,
            0x006E | 0x004E => Self::N,
            0x006F | 0x004F => Self::O,
            0x0070 | 0x0050 => Self::P,
            0x0071 | 0x0051 => Self::Q,
            0x0072 | 0x0052 => Self::R,
            0x0073 | 0x0053 => Self::S,
            0x0074 | 0x0054 => Self::T,
            0x0075 | 0x0055 => Self::U,
            0x0076 | 0x0056 => Self::V,
            0x0077 | 0x0057 => Self::W,
            0x0078 | 0x0058 => Self::X,
            0x0079 | 0x0059 => Self::Y,
            0x007A | 0x005A => Self::Z,
            0x0030 => Self::Digit0,
            0x0031 => Self::Digit1,
            0x0032 => Self::Digit2,
            0x0033 => Self::Digit3,
            0x0034 => Self::Digit4,
            0x0035 => Self::Digit5,
            0x0036 => Self::Digit6,
            0x0037 => Self::Digit7,
            0x0038 => Self::Digit8,
            0x0039 => Self::Digit9,
            0xFFBE => Self::F1,
            0xFFBF => Self::F2,
            0xFFC0 => Self::F3,
            0xFFC1 => Self::F4,
            0xFFC2 => Self::F5,
            0xFFC3 => Self::F6,
            0xFFC4 => Self::F7,
            0xFFC5 => Self::F8,
            0xFFC6 => Self::F9,
            0xFFC7 => Self::F10,
            0xFFC8 => Self::F11,
            0xFFC9 => Self::F12,
            0x0020 => Self::Space,
            0xFF0D => Self::Enter,
            0xFF1B => Self::Escape,
            0xFF09 => Self::Tab,
            0xFF08 => Self::Backspace,
            0xFFFF => Self::Delete,
            0xFF51 => Self::Left,
            0xFF52 => Self::Up,
            0xFF53 => Self::Right,
            0xFF54 => Self::Down,
            0x002C => Self::Comma,
            0x002E => Self::Period,
            0x002F => Self::Slash,
            0x003B => Self::Semicolon,
            0x002D => Self::Minus,
            0x003D => Self::Equal,
            0x005B => Self::BracketLeft,
            0x005D => Self::BracketRight,
            0x005C => Self::Backslash,
            0x0060 => Self::Grave,
            other => return Err(format!("unknown X11 keysym 0x{other:04X}")),
        };
        Ok(key)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct X11HotkeySpec {
    pub(crate) keysym: u32,
    pub(crate) modifiers: u32,
}

impl From<HotkeyChord> for X11HotkeySpec {
    fn from(chord: HotkeyChord) -> Self {
        Self {
            keysym: X11Keysym::from(chord.key).0,
            modifiers: X11ModifierMask::from(chord.modifiers).0,
        }
    }
}

impl TryFrom<X11HotkeySpec> for HotkeyChord {
    type Error = String;

    fn try_from(spec: X11HotkeySpec) -> Result<Self, Self::Error> {
        Ok(Self {
            modifiers: HotkeyModifiers::from(X11ModifierMask(spec.modifiers)),
            key: HotkeyKey::try_from(X11Keysym(spec.keysym))?,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct XdgKeyName(pub(crate) String);

impl From<HotkeyKey> for XdgKeyName {
    fn from(key: HotkeyKey) -> Self {
        let name = match key {
            HotkeyKey::A => "a",
            HotkeyKey::B => "b",
            HotkeyKey::C => "c",
            HotkeyKey::D => "d",
            HotkeyKey::E => "e",
            HotkeyKey::F => "f",
            HotkeyKey::G => "g",
            HotkeyKey::H => "h",
            HotkeyKey::I => "i",
            HotkeyKey::J => "j",
            HotkeyKey::K => "k",
            HotkeyKey::L => "l",
            HotkeyKey::M => "m",
            HotkeyKey::N => "n",
            HotkeyKey::O => "o",
            HotkeyKey::P => "p",
            HotkeyKey::Q => "q",
            HotkeyKey::R => "r",
            HotkeyKey::S => "s",
            HotkeyKey::T => "t",
            HotkeyKey::U => "u",
            HotkeyKey::V => "v",
            HotkeyKey::W => "w",
            HotkeyKey::X => "x",
            HotkeyKey::Y => "y",
            HotkeyKey::Z => "z",
            HotkeyKey::Digit0 => "0",
            HotkeyKey::Digit1 => "1",
            HotkeyKey::Digit2 => "2",
            HotkeyKey::Digit3 => "3",
            HotkeyKey::Digit4 => "4",
            HotkeyKey::Digit5 => "5",
            HotkeyKey::Digit6 => "6",
            HotkeyKey::Digit7 => "7",
            HotkeyKey::Digit8 => "8",
            HotkeyKey::Digit9 => "9",
            HotkeyKey::F1 => "F1",
            HotkeyKey::F2 => "F2",
            HotkeyKey::F3 => "F3",
            HotkeyKey::F4 => "F4",
            HotkeyKey::F5 => "F5",
            HotkeyKey::F6 => "F6",
            HotkeyKey::F7 => "F7",
            HotkeyKey::F8 => "F8",
            HotkeyKey::F9 => "F9",
            HotkeyKey::F10 => "F10",
            HotkeyKey::F11 => "F11",
            HotkeyKey::F12 => "F12",
            HotkeyKey::Space => "space",
            HotkeyKey::Enter => "Return",
            HotkeyKey::Escape => "Escape",
            HotkeyKey::Tab => "Tab",
            HotkeyKey::Backspace => "BackSpace",
            HotkeyKey::Delete => "Delete",
            HotkeyKey::Up => "Up",
            HotkeyKey::Down => "Down",
            HotkeyKey::Left => "Left",
            HotkeyKey::Right => "Right",
            HotkeyKey::Comma => "comma",
            HotkeyKey::Period => "period",
            HotkeyKey::Slash => "slash",
            HotkeyKey::Semicolon => "semicolon",
            HotkeyKey::Minus => "minus",
            HotkeyKey::Equal => "equal",
            HotkeyKey::BracketLeft => "bracketleft",
            HotkeyKey::BracketRight => "bracketright",
            HotkeyKey::Backslash => "backslash",
            HotkeyKey::Grave => "grave",
        };
        Self(name.to_string())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct XdgShortcutTrigger(pub(crate) String);

impl From<HotkeyChord> for XdgShortcutTrigger {
    fn from(chord: HotkeyChord) -> Self {
        let mut parts: Vec<String> = Vec::with_capacity(5);
        if chord.modifiers.control {
            parts.push("CTRL".to_string());
        }
        if chord.modifiers.alt {
            parts.push("ALT".to_string());
        }
        if chord.modifiers.shift {
            parts.push("SHIFT".to_string());
        }
        if chord.modifiers.super_key {
            parts.push("LOGO".to_string());
        }
        parts.push(XdgKeyName::from(chord.key).0);
        Self(parts.join("+"))
    }
}

impl TryFrom<&XdgShortcutTrigger> for HotkeyChord {
    type Error = String;

    fn try_from(trigger: &XdgShortcutTrigger) -> Result<Self, Self::Error> {
        let trimmed = trigger.0.trim();
        if trimmed.is_empty() {
            return Err("XDG shortcut trigger must not be empty".to_string());
        }
        let mut modifiers = HotkeyModifiers::default();
        let mut parsed_key = None;
        for segment in trimmed.split('+') {
            let token = segment.trim();
            if token.is_empty() {
                return Err(format!("empty segment in XDG trigger `{trimmed}`"));
            }
            match token {
                "CTRL" => modifiers.control = true,
                "ALT" => modifiers.alt = true,
                "SHIFT" => modifiers.shift = true,
                "LOGO" => modifiers.super_key = true,
                key_token => {
                    let key = HotkeyKey::try_from(key_token).map_err(|err| err.0)?;
                    if parsed_key.is_some() {
                        return Err(format!("multiple keys in XDG trigger `{trimmed}`"));
                    }
                    parsed_key = Some(key);
                }
            }
        }
        let Some(key) = parsed_key else {
            return Err(format!("missing key in XDG trigger `{trimmed}`"));
        };
        Ok(Self { modifiers, key })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LinuxHotkeySpec {
    pub(crate) xdg_trigger: String,
    pub(crate) x11_keysym: u32,
    pub(crate) x11_modifiers: u32,
}

impl From<HotkeyChord> for LinuxHotkeySpec {
    fn from(chord: HotkeyChord) -> Self {
        let x11 = X11HotkeySpec::from(chord);
        Self {
            xdg_trigger: XdgShortcutTrigger::from(chord).0,
            x11_keysym: x11.keysym,
            x11_modifiers: x11.modifiers,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LinuxPortalCommand {
    pub(crate) program: String,
    pub(crate) args: Vec<String>,
}

impl From<(&str, &str)> for LinuxPortalCommand {
    fn from((handle_token, session_token): (&str, &str)) -> Self {
        Self {
            program: "gdbus".to_string(),
            args: vec![
                "call".to_string(),
                "--session".to_string(),
                "--dest".to_string(),
                "org.freedesktop.portal.Desktop".to_string(),
                "--object-path".to_string(),
                "/org/freedesktop/portal/desktop".to_string(),
                "--method".to_string(),
                "org.freedesktop.portal.GlobalShortcuts.CreateSession".to_string(),
                format!(
                    "{{'handle_token': <'{handle_token}'>, 'session_handle_token': <'{session_token}'>}}"
                ),
            ],
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LinuxPortalBindCommand(pub(crate) LinuxPortalCommand);

impl From<(&str, &str, &str, &str)> for LinuxPortalBindCommand {
    fn from((session_path, shortcut_id, trigger, handle_token): (&str, &str, &str, &str)) -> Self {
        Self(LinuxPortalCommand {
            program: "gdbus".to_string(),
            args: vec![
                "call".to_string(),
                "--session".to_string(),
                "--dest".to_string(),
                "org.freedesktop.portal.Desktop".to_string(),
                "--object-path".to_string(),
                "/org/freedesktop/portal/desktop".to_string(),
                "--method".to_string(),
                "org.freedesktop.portal.GlobalShortcuts.BindShortcuts".to_string(),
                session_path.to_string(),
                format!(
                    "[('{shortcut_id}', {{'description': <'{shortcut_id}'>, 'preferred_trigger': <'{trigger}'>}})]"
                ),
                String::new(),
                format!("{{'handle_token': <'{handle_token}'>}}"),
            ],
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LinuxPortalSessionPath(pub(crate) String);

impl TryFrom<(&str, &str)> for LinuxPortalSessionPath {
    type Error = String;

    fn try_from((stdout, session_token): (&str, &str)) -> Result<Self, Self::Error> {
        let Some((_, rest)) = stdout.split_once("objectpath '") else {
            return Err("missing portal objectpath".to_string());
        };
        let Some((request_path, _)) = rest.split_once('\'') else {
            return Err("unterminated portal objectpath".to_string());
        };
        let prefix = "/org/freedesktop/portal/desktop/request/";
        let Some(after_prefix) = request_path.strip_prefix(prefix) else {
            return Err(format!("unexpected portal request path `{request_path}`"));
        };
        let Some((sender, _)) = after_prefix.split_once('/') else {
            return Err(format!("missing sender in portal path `{request_path}`"));
        };
        if sender.is_empty() || session_token.is_empty() {
            return Err("portal sender or session token is empty".to_string());
        }
        Ok(Self(format!(
            "/org/freedesktop/portal/desktop/session/{sender}/{session_token}"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_x11_keysym_and_xdg_trigger_roundtrips() {
        let chord = HotkeyChord {
            modifiers: HotkeyModifiers {
                shift: true,
                control: true,
                alt: false,
                super_key: true,
            },
            key: HotkeyKey::K,
        };
        let spec = LinuxHotkeySpec::from(chord);
        assert_eq!(spec.xdg_trigger, "CTRL+SHIFT+LOGO+k");
        assert_eq!(spec.x11_keysym, 0x006B);
        assert_eq!(
            spec.x11_modifiers,
            X11_CONTROL_MASK | X11_SHIFT_MASK | X11_MOD4_MASK
        );

        let x11 = X11HotkeySpec::from(chord);
        assert_eq!(HotkeyChord::try_from(x11).expect("x11 roundtrip"), chord);

        let trigger = XdgShortcutTrigger::from(chord);
        assert_eq!(
            HotkeyChord::try_from(&trigger).expect("xdg roundtrip"),
            chord
        );

        let combos = X11LockMaskCombos::from(spec.x11_modifiers).0;
        assert_eq!(combos[0], spec.x11_modifiers);
        assert_eq!(combos[1], spec.x11_modifiers | X11_LOCK_MASK);
        assert_eq!(combos[2], spec.x11_modifiers | X11_MOD2_MASK);
        assert_eq!(
            combos[3],
            spec.x11_modifiers | X11_LOCK_MASK | X11_MOD2_MASK
        );
    }

    #[test]
    fn roundtrips_all_keys_across_x11_and_xdg() {
        let all_keys = [
            HotkeyKey::A,
            HotkeyKey::B,
            HotkeyKey::C,
            HotkeyKey::D,
            HotkeyKey::E,
            HotkeyKey::F,
            HotkeyKey::G,
            HotkeyKey::H,
            HotkeyKey::I,
            HotkeyKey::J,
            HotkeyKey::K,
            HotkeyKey::L,
            HotkeyKey::M,
            HotkeyKey::N,
            HotkeyKey::O,
            HotkeyKey::P,
            HotkeyKey::Q,
            HotkeyKey::R,
            HotkeyKey::S,
            HotkeyKey::T,
            HotkeyKey::U,
            HotkeyKey::V,
            HotkeyKey::W,
            HotkeyKey::X,
            HotkeyKey::Y,
            HotkeyKey::Z,
            HotkeyKey::Digit0,
            HotkeyKey::Digit1,
            HotkeyKey::Digit2,
            HotkeyKey::Digit3,
            HotkeyKey::Digit4,
            HotkeyKey::Digit5,
            HotkeyKey::Digit6,
            HotkeyKey::Digit7,
            HotkeyKey::Digit8,
            HotkeyKey::Digit9,
            HotkeyKey::F1,
            HotkeyKey::F2,
            HotkeyKey::F3,
            HotkeyKey::F4,
            HotkeyKey::F5,
            HotkeyKey::F6,
            HotkeyKey::F7,
            HotkeyKey::F8,
            HotkeyKey::F9,
            HotkeyKey::F10,
            HotkeyKey::F11,
            HotkeyKey::F12,
            HotkeyKey::Space,
            HotkeyKey::Enter,
            HotkeyKey::Escape,
            HotkeyKey::Tab,
            HotkeyKey::Backspace,
            HotkeyKey::Delete,
            HotkeyKey::Up,
            HotkeyKey::Down,
            HotkeyKey::Left,
            HotkeyKey::Right,
            HotkeyKey::Comma,
            HotkeyKey::Period,
            HotkeyKey::Slash,
            HotkeyKey::Semicolon,
            HotkeyKey::Minus,
            HotkeyKey::Equal,
            HotkeyKey::BracketLeft,
            HotkeyKey::BracketRight,
            HotkeyKey::Backslash,
            HotkeyKey::Grave,
        ];
        for key in all_keys {
            let sym = X11Keysym::from(key);
            assert_eq!(HotkeyKey::try_from(sym).expect("x11 key"), key);

            let chord = HotkeyChord {
                modifiers: HotkeyModifiers {
                    alt: true,
                    ..HotkeyModifiers::default()
                },
                key,
            };
            let trigger = XdgShortcutTrigger::from(chord);
            assert_eq!(HotkeyChord::try_from(&trigger).expect("xdg key"), chord);
        }
    }

    #[test]
    fn builds_portal_commands_and_parses_session_path() {
        let create = LinuxPortalCommand::from(("vmux_req_1", "vmux_sess_1"));
        assert_eq!(create.program, "gdbus");
        assert!(create.args.last().expect("opts").contains("vmux_sess_1"));

        let bind = LinuxPortalBindCommand::from((
            "/org/freedesktop/portal/desktop/session/1_42/vmux_sess_1",
            "vmux_1",
            "CTRL+SHIFT+k",
            "vmux_bind_1",
        ))
        .0;
        assert!(bind.args.iter().any(|arg| arg.contains("CTRL+SHIFT+k")));

        let path = LinuxPortalSessionPath::try_from((
            "(objectpath '/org/freedesktop/portal/desktop/request/1_42/vmux_req_1',)",
            "vmux_sess_1",
        ))
        .expect("parse session path");
        assert_eq!(
            path.0,
            "/org/freedesktop/portal/desktop/session/1_42/vmux_sess_1"
        );
        assert!(HotkeyChord::try_from(&XdgShortcutTrigger("CTRL+".to_string())).is_err());
    }
}
