use std::ops::{BitAnd, BitAndAssign, BitOr, BitOrAssign, Not};

use serde::{Deserialize, Serialize};
use vte::Params;

use super::cell::{TerminalGrid, TerminalModes};

pub const KITTY_KEYBOARD_MAX_STACK_DEPTH: usize = 32;
pub const KITTY_FLAG_DISAMBIGUATE: u8 = 1 << 0;
pub const KITTY_FLAG_REPORT_EVENTS: u8 = 1 << 1;
pub const KITTY_FLAG_REPORT_ALTERNATE: u8 = 1 << 2;
pub const KITTY_FLAG_REPORT_ALL_KEYS: u8 = 1 << 3;
pub const KITTY_FLAG_REPORT_TEXT: u8 = 1 << 4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct KittyKeyModifiers(pub u8);

impl KittyKeyModifiers {
    pub const NONE: Self = Self(0);
    pub const SHIFT: Self = Self(1 << 0);
    pub const ALT: Self = Self(1 << 1);
    pub const CTRL: Self = Self(1 << 2);
    pub const SUPER: Self = Self(1 << 3);
    pub const HYPER: Self = Self(1 << 4);
    pub const META: Self = Self(1 << 5);
    pub const CAPS_LOCK: Self = Self(1 << 6);
    pub const NUM_LOCK: Self = Self(1 << 7);
}

impl BitOr for KittyKeyModifiers {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        Self(self.0 | rhs.0)
    }
}

impl BitOrAssign for KittyKeyModifiers {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl BitAnd for KittyKeyModifiers {
    type Output = Self;

    fn bitand(self, rhs: Self) -> Self::Output {
        Self(self.0 & rhs.0)
    }
}

impl BitAndAssign for KittyKeyModifiers {
    fn bitand_assign(&mut self, rhs: Self) {
        self.0 &= rhs.0;
    }
}

impl Not for KittyKeyModifiers {
    type Output = Self;

    fn not(self) -> Self::Output {
        Self(!self.0)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum KittyKeyEventType {
    #[default]
    Press,
    Repeat,
    Release,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum KittyKey {
    Char(char),
    Escape,
    Enter,
    Tab,
    Backspace,
    Insert,
    Delete,
    Left,
    Right,
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
    F(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct KittyKeyInput {
    pub key: KittyKey,
    pub modifiers: KittyKeyModifiers,
    pub event_type: KittyKeyEventType,
    pub flags: u8,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct KittyKeyEncoded(pub Vec<u8>);

#[derive(Clone, Copy)]
struct EncodeCsiU;

impl From<(u32, KittyKeyModifiers, KittyKeyEventType, u8, &mut Vec<u8>)> for EncodeCsiU {
    fn from(
        (codepoint, modifiers, event_type, flags, out): (
            u32,
            KittyKeyModifiers,
            KittyKeyEventType,
            u8,
            &mut Vec<u8>,
        ),
    ) -> Self {
        let mod_val = u16::from(modifiers.0) + 1;
        let report_events = (flags & KITTY_FLAG_REPORT_EVENTS) != 0;
        let event_code = match event_type {
            KittyKeyEventType::Press => 1u8,
            KittyKeyEventType::Repeat => 2u8,
            KittyKeyEventType::Release => 3u8,
        };
        if report_events && event_code != 1 {
            out.extend_from_slice(format!("\x1b[{codepoint};{mod_val}:{event_code}u").as_bytes());
        } else if mod_val > 1 {
            out.extend_from_slice(format!("\x1b[{codepoint};{mod_val}u").as_bytes());
        } else {
            out.extend_from_slice(format!("\x1b[{codepoint}u").as_bytes());
        }
        Self
    }
}

#[derive(Clone, Copy)]
struct EncodeFunctionalKey;

impl
    From<(
        KittyKey,
        KittyKeyModifiers,
        KittyKeyEventType,
        u8,
        &mut Vec<u8>,
    )> for EncodeFunctionalKey
{
    fn from(
        (key, modifiers, event_type, flags, out): (
            KittyKey,
            KittyKeyModifiers,
            KittyKeyEventType,
            u8,
            &mut Vec<u8>,
        ),
    ) -> Self {
        let mod_val = u16::from(modifiers.0) + 1;
        let report_events = (flags & KITTY_FLAG_REPORT_EVENTS) != 0;
        let event_code = match event_type {
            KittyKeyEventType::Press => 1u8,
            KittyKeyEventType::Repeat => 2u8,
            KittyKeyEventType::Release => 3u8,
        };
        let needs_event = report_events && event_code != 1;
        let needs_params = mod_val > 1 || needs_event;
        let letter = match key {
            KittyKey::Up => Some('A'),
            KittyKey::Down => Some('B'),
            KittyKey::Right => Some('C'),
            KittyKey::Left => Some('D'),
            KittyKey::End => Some('F'),
            KittyKey::Home => Some('H'),
            KittyKey::F(1) => Some('P'),
            KittyKey::F(2) => Some('Q'),
            KittyKey::F(3) => Some('R'),
            KittyKey::F(4) => Some('S'),
            _ => None,
        };
        if let Some(ch) = letter {
            if needs_event {
                out.extend_from_slice(format!("\x1b[1;{mod_val}:{event_code}{ch}").as_bytes());
            } else if needs_params {
                out.extend_from_slice(format!("\x1b[1;{mod_val}{ch}").as_bytes());
            } else if matches!(
                key,
                KittyKey::F(1) | KittyKey::F(2) | KittyKey::F(3) | KittyKey::F(4)
            ) {
                if (flags & (KITTY_FLAG_DISAMBIGUATE | KITTY_FLAG_REPORT_ALL_KEYS)) != 0 {
                    out.extend_from_slice(format!("\x1b[1{ch}").as_bytes());
                } else {
                    out.extend_from_slice(format!("\x1bO{ch}").as_bytes());
                }
            } else {
                out.extend_from_slice(format!("\x1b[{ch}").as_bytes());
            }
            return Self;
        }
        let tilde = match key {
            KittyKey::Insert => Some(2u8),
            KittyKey::Delete => Some(3u8),
            KittyKey::PageUp => Some(5u8),
            KittyKey::PageDown => Some(6u8),
            KittyKey::F(5) => Some(15u8),
            KittyKey::F(6) => Some(17u8),
            KittyKey::F(7) => Some(18u8),
            KittyKey::F(8) => Some(19u8),
            KittyKey::F(9) => Some(20u8),
            KittyKey::F(10) => Some(21u8),
            KittyKey::F(11) => Some(23u8),
            KittyKey::F(12) => Some(24u8),
            _ => None,
        };
        if let Some(num) = tilde {
            if needs_event {
                out.extend_from_slice(format!("\x1b[{num};{mod_val}:{event_code}~").as_bytes());
            } else if needs_params {
                out.extend_from_slice(format!("\x1b[{num};{mod_val}~").as_bytes());
            } else {
                out.extend_from_slice(format!("\x1b[{num}~").as_bytes());
            }
        }
        Self
    }
}

#[derive(Clone, Copy)]
struct EncodeLegacyChar;

impl From<(char, KittyKeyModifiers, &mut Vec<u8>)> for EncodeLegacyChar {
    fn from((ch, modifiers, out): (char, KittyKeyModifiers, &mut Vec<u8>)) -> Self {
        let has_alt = (modifiers & KittyKeyModifiers::ALT) != KittyKeyModifiers::NONE;
        let has_ctrl = (modifiers & KittyKeyModifiers::CTRL) != KittyKeyModifiers::NONE;
        if has_alt {
            out.push(0x1B);
        }
        if has_ctrl && ch.is_ascii_alphabetic() {
            let lower = ch.to_ascii_lowercase() as u8;
            out.push(lower - b'a' + 1);
            return Self;
        }
        let mut buf = [0u8; 4];
        let encoded = ch.encode_utf8(&mut buf);
        out.extend_from_slice(encoded.as_bytes());
        Self
    }
}

impl From<KittyKeyInput> for KittyKeyEncoded {
    fn from(input: KittyKeyInput) -> Self {
        let mut out = Vec::new();
        let report_events = (input.flags & KITTY_FLAG_REPORT_EVENTS) != 0;
        if input.event_type == KittyKeyEventType::Release && !report_events {
            return Self(out);
        }
        let disambiguate = (input.flags & KITTY_FLAG_DISAMBIGUATE) != 0;
        let report_all = (input.flags & KITTY_FLAG_REPORT_ALL_KEYS) != 0;
        let non_press_event = report_events && input.event_type != KittyKeyEventType::Press;
        let disambig_mods = KittyKeyModifiers::CTRL
            | KittyKeyModifiers::ALT
            | KittyKeyModifiers::SUPER
            | KittyKeyModifiers::HYPER
            | KittyKeyModifiers::META;
        let has_any_mod = input.modifiers != KittyKeyModifiers::NONE;
        let has_disambig_mod = (input.modifiers & disambig_mods) != KittyKeyModifiers::NONE;
        match input.key {
            KittyKey::Escape => {
                if disambiguate || report_all || has_any_mod || non_press_event {
                    let _ = EncodeCsiU::from((
                        27u32,
                        input.modifiers,
                        input.event_type,
                        input.flags,
                        &mut out,
                    ));
                } else {
                    out.push(0x1B);
                }
            }
            KittyKey::Enter => {
                if report_all || ((disambiguate || report_events) && has_any_mod) || non_press_event
                {
                    let _ = EncodeCsiU::from((
                        13u32,
                        input.modifiers,
                        input.event_type,
                        input.flags,
                        &mut out,
                    ));
                } else {
                    out.push(b'\r');
                }
            }
            KittyKey::Tab => {
                if report_all || ((disambiguate || report_events) && has_any_mod) || non_press_event
                {
                    let _ = EncodeCsiU::from((
                        9u32,
                        input.modifiers,
                        input.event_type,
                        input.flags,
                        &mut out,
                    ));
                } else if input.modifiers == KittyKeyModifiers::SHIFT {
                    out.extend_from_slice(b"\x1b[Z");
                } else {
                    out.push(b'\t');
                }
            }
            KittyKey::Backspace => {
                if report_all || ((disambiguate || report_events) && has_any_mod) || non_press_event
                {
                    let _ = EncodeCsiU::from((
                        127u32,
                        input.modifiers,
                        input.event_type,
                        input.flags,
                        &mut out,
                    ));
                } else {
                    out.push(0x7F);
                }
            }
            KittyKey::Char(ch) => {
                if report_all || (disambiguate && has_disambig_mod) || non_press_event {
                    let _ = EncodeCsiU::from((
                        u32::from(ch),
                        input.modifiers,
                        input.event_type,
                        input.flags,
                        &mut out,
                    ));
                } else {
                    let _ = EncodeLegacyChar::from((ch, input.modifiers, &mut out));
                }
            }
            functional => {
                let _ = EncodeFunctionalKey::from((
                    functional,
                    input.modifiers,
                    input.event_type,
                    input.flags,
                    &mut out,
                ));
            }
        }
        Self(out)
    }
}

#[derive(Clone, Copy)]
pub(super) struct CsiKittyOp;

impl From<(&mut TerminalGrid, &mut TerminalModes, &Params, &[u8])> for CsiKittyOp {
    fn from(
        (grid, modes, params, intermediates): (
            &mut TerminalGrid,
            &mut TerminalModes,
            &Params,
            &[u8],
        ),
    ) -> Self {
        let mut iter = params.iter();
        let p1 = iter.next().and_then(|s| s.first().copied()).unwrap_or(0);
        let p2 = iter.next().and_then(|s| s.first().copied()).unwrap_or(1);
        let stack = if modes.alt_screen {
            &mut grid.alternate.kitty_keyboard_stack
        } else {
            &mut grid.primary.kitty_keyboard_stack
        };
        match intermediates {
            b"?" => {
                let flags = stack.last().copied().unwrap_or(0);
                modes.kitty_keyboard_flags = flags;
                grid.pending_replies
                    .push(format!("\x1b[?{flags}u").into_bytes());
            }
            b">" => {
                let flags = (p1 & 0x1F) as u8;
                if stack.len() >= KITTY_KEYBOARD_MAX_STACK_DEPTH {
                    stack.remove(0);
                }
                stack.push(flags);
                modes.kitty_keyboard_flags = flags;
            }
            b"<" => {
                let count = usize::from(p1.max(1));
                let new_len = stack.len().saturating_sub(count);
                stack.truncate(new_len);
                modes.kitty_keyboard_flags = stack.last().copied().unwrap_or(0);
            }
            b"=" => {
                let flags = (p1 & 0x1F) as u8;
                let current = stack.last().copied().unwrap_or(0);
                let updated = match p2 {
                    2 => current | flags,
                    3 => current & !flags,
                    _ => flags,
                };
                if let Some(top) = stack.last_mut() {
                    *top = updated;
                } else {
                    stack.push(updated);
                }
                modes.kitty_keyboard_flags = updated;
            }
            _ => {}
        }
        Self
    }
}
