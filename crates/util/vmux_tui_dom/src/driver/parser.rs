use crate::input::{
    TuiKeyCode, TuiKeyEvent, TuiKeyModifiers, TuiMouseButton, TuiMouseEvent, TuiMouseKind,
    TuiTerminalInput,
};

#[derive(Default)]
pub struct InputParser {
    in_paste: bool,
    paste_buffer: String,
}

impl InputParser {
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<TuiTerminalInput> {
        let mut output = Vec::new();
        let mut idx = 0;
        while idx < bytes.len() {
            if self.in_paste {
                if bytes[idx..].starts_with(b"\x1b[201~") {
                    self.in_paste = false;
                    output.push(TuiTerminalInput::Paste(std::mem::take(
                        &mut self.paste_buffer,
                    )));
                    idx += 6;
                    continue;
                }
                let (ch, len) = decode_utf8_char(&bytes[idx..]);
                self.paste_buffer.push(ch);
                idx += len;
                continue;
            }
            if bytes[idx..].starts_with(b"\x1b[200~") {
                self.in_paste = true;
                self.paste_buffer.clear();
                idx += 6;
                continue;
            }
            if bytes[idx] == 0x1b {
                if idx + 1 >= bytes.len() {
                    output.push(TuiTerminalInput::Key(TuiKeyEvent::new(TuiKeyCode::Esc)));
                    idx += 1;
                    continue;
                }
                if bytes[idx + 1] == b'['
                    && let Some((event, consumed)) = parse_csi(&bytes[idx + 2..])
                {
                    if let Some(event) = event {
                        output.push(event);
                    }
                    idx += 2 + consumed;
                    continue;
                }
                if bytes[idx + 1] == b'O'
                    && idx + 2 < bytes.len()
                    && let Some(code) = parse_ss3(bytes[idx + 2])
                {
                    output.push(TuiTerminalInput::Key(TuiKeyEvent::new(code)));
                    idx += 3;
                    continue;
                }
                let (ch, len) = decode_utf8_char(&bytes[idx + 1..]);
                output.push(TuiTerminalInput::Key(TuiKeyEvent::with_modifiers(
                    TuiKeyCode::Char(ch),
                    TuiKeyModifiers {
                        alt: true,
                        ..TuiKeyModifiers::default()
                    },
                )));
                idx += 1 + len;
                continue;
            }
            let (event, consumed) = parse_plain_byte(&bytes[idx..]);
            output.push(event);
            idx += consumed;
        }
        output
    }
}

fn parse_plain_byte(slice: &[u8]) -> (TuiTerminalInput, usize) {
    match slice[0] {
        b'\r' | b'\n' => (
            TuiTerminalInput::Key(TuiKeyEvent::new(TuiKeyCode::Enter)),
            1,
        ),
        b'\t' => (TuiTerminalInput::Key(TuiKeyEvent::new(TuiKeyCode::Tab)), 1),
        0x7f | 0x08 => (
            TuiTerminalInput::Key(TuiKeyEvent::new(TuiKeyCode::Backspace)),
            1,
        ),
        1..=26 => {
            let ch = (b'a' + (slice[0] - 1)) as char;
            (
                TuiTerminalInput::Key(TuiKeyEvent::with_modifiers(
                    TuiKeyCode::Char(ch),
                    TuiKeyModifiers {
                        ctrl: true,
                        ..TuiKeyModifiers::default()
                    },
                )),
                1,
            )
        }
        _ => {
            let (ch, len) = decode_utf8_char(slice);
            let shift = ch.is_ascii_uppercase();
            (
                TuiTerminalInput::Key(TuiKeyEvent::with_modifiers(
                    TuiKeyCode::Char(ch),
                    TuiKeyModifiers {
                        shift,
                        ..TuiKeyModifiers::default()
                    },
                )),
                len,
            )
        }
    }
}

fn decode_utf8_char(slice: &[u8]) -> (char, usize) {
    match std::str::from_utf8(slice) {
        Ok(valid) => valid
            .chars()
            .next()
            .map(|ch| (ch, ch.len_utf8()))
            .unwrap_or(('\u{FFFD}', 1)),
        Err(error) => {
            if error.valid_up_to() > 0 {
                let valid = &slice[..error.valid_up_to()];
                if let Ok(text) = std::str::from_utf8(valid)
                    && let Some(ch) = text.chars().next()
                {
                    return (ch, ch.len_utf8());
                }
            }
            ('\u{FFFD}', error.error_len().unwrap_or(1))
        }
    }
}

fn parse_ss3(byte: u8) -> Option<TuiKeyCode> {
    match byte {
        b'A' => Some(TuiKeyCode::Up),
        b'B' => Some(TuiKeyCode::Down),
        b'C' => Some(TuiKeyCode::Right),
        b'D' => Some(TuiKeyCode::Left),
        b'H' => Some(TuiKeyCode::Home),
        b'F' => Some(TuiKeyCode::End),
        b'P' => Some(TuiKeyCode::Function(1)),
        b'Q' => Some(TuiKeyCode::Function(2)),
        b'R' => Some(TuiKeyCode::Function(3)),
        b'S' => Some(TuiKeyCode::Function(4)),
        _ => None,
    }
}

fn parse_csi(slice: &[u8]) -> Option<(Option<TuiTerminalInput>, usize)> {
    let end = slice
        .iter()
        .position(|&byte| (0x40..=0x7e).contains(&byte))?;
    let final_byte = slice[end];
    let params = std::str::from_utf8(&slice[..end]).ok()?;
    let consumed = end + 1;
    if let Some(mouse) = params.strip_prefix('<')
        && matches!(final_byte, b'M' | b'm')
    {
        return Some((
            parse_sgr_mouse(mouse, final_byte == b'M').map(TuiTerminalInput::Mouse),
            consumed,
        ));
    }
    if final_byte == b'I' && params.is_empty() {
        return Some((Some(TuiTerminalInput::FocusGained), consumed));
    }
    if final_byte == b'O' && params.is_empty() {
        return Some((Some(TuiTerminalInput::FocusLost), consumed));
    }
    if final_byte == b'u' {
        return Some((parse_kitty_key(params).map(TuiTerminalInput::Key), consumed));
    }
    let event = parse_legacy_csi_key(params, final_byte).map(TuiTerminalInput::Key);
    Some((event, consumed))
}

fn parse_sgr_mouse(params: &str, pressed: bool) -> Option<TuiMouseEvent> {
    let mut parts = params.split(';');
    let code = parts.next()?.parse::<u16>().ok()?;
    let col = parts.next()?.parse::<u16>().ok()?.saturating_sub(1);
    let row = parts.next()?.parse::<u16>().ok()?.saturating_sub(1);
    let modifiers = TuiKeyModifiers {
        shift: (code & 4) != 0,
        alt: (code & 8) != 0,
        ctrl: (code & 16) != 0,
        super_key: false,
    };
    let is_motion = (code & 32) != 0;
    let is_wheel = (code & 64) != 0;
    let button = match code & 3 {
        0 => TuiMouseButton::Left,
        1 => TuiMouseButton::Middle,
        2 => TuiMouseButton::Right,
        _ => TuiMouseButton::Left,
    };
    let kind = if is_wheel {
        if (code & 1) == 0 {
            TuiMouseKind::ScrollUp
        } else {
            TuiMouseKind::ScrollDown
        }
    } else if is_motion {
        if (code & 3) == 3 {
            TuiMouseKind::Move
        } else {
            TuiMouseKind::Drag(button)
        }
    } else if pressed {
        TuiMouseKind::Down(button)
    } else {
        TuiMouseKind::Up(button)
    };
    Some(TuiMouseEvent {
        kind,
        col,
        row,
        modifiers,
    })
}

fn parse_kitty_key(params: &str) -> Option<TuiKeyEvent> {
    let mut parts = params.split(';');
    let codepoint = parts.next()?.split(':').next()?.parse::<u32>().ok()?;
    let mod_field = parts
        .next()
        .and_then(|value| value.split(':').next())
        .and_then(|value| value.parse::<u16>().ok())
        .unwrap_or(1);
    let modifiers = decode_csi_modifiers(mod_field);
    let code = match codepoint {
        13 => TuiKeyCode::Enter,
        27 => TuiKeyCode::Esc,
        9 => {
            if modifiers.shift {
                TuiKeyCode::BackTab
            } else {
                TuiKeyCode::Tab
            }
        }
        127 => TuiKeyCode::Backspace,
        value => TuiKeyCode::Char(char::from_u32(value)?),
    };
    Some(TuiKeyEvent::with_modifiers(code, modifiers))
}

fn parse_legacy_csi_key(params: &str, final_byte: u8) -> Option<TuiKeyEvent> {
    let modifiers = params
        .split(';')
        .nth(1)
        .and_then(|value| value.parse::<u16>().ok())
        .map(decode_csi_modifiers)
        .unwrap_or_default();
    let code = match final_byte {
        b'A' => TuiKeyCode::Up,
        b'B' => TuiKeyCode::Down,
        b'C' => TuiKeyCode::Right,
        b'D' => TuiKeyCode::Left,
        b'H' => TuiKeyCode::Home,
        b'F' => TuiKeyCode::End,
        b'Z' => TuiKeyCode::BackTab,
        b'~' => match params.split(';').next()?.parse::<u16>().ok()? {
            1 | 7 => TuiKeyCode::Home,
            3 => TuiKeyCode::Delete,
            4 | 8 => TuiKeyCode::End,
            5 => TuiKeyCode::PageUp,
            6 => TuiKeyCode::PageDown,
            15 => TuiKeyCode::Function(5),
            17 => TuiKeyCode::Function(6),
            18 => TuiKeyCode::Function(7),
            19 => TuiKeyCode::Function(8),
            20 => TuiKeyCode::Function(9),
            21 => TuiKeyCode::Function(10),
            23 => TuiKeyCode::Function(11),
            24 => TuiKeyCode::Function(12),
            _ => return None,
        },
        _ => return None,
    };
    Some(TuiKeyEvent::with_modifiers(code, modifiers))
}

fn decode_csi_modifiers(encoded: u16) -> TuiKeyModifiers {
    let bits = encoded.saturating_sub(1);
    TuiKeyModifiers {
        shift: (bits & 1) != 0,
        alt: (bits & 2) != 0,
        ctrl: (bits & 4) != 0,
        super_key: (bits & 8) != 0,
    }
}
