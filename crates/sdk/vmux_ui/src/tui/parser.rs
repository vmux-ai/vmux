use crate::tui::input::{
    TuiKeyCode, TuiKeyEvent, TuiKeyModifiers, TuiMouseButton, TuiMouseEvent, TuiMouseKind,
    TuiTerminalInput,
};

#[derive(Default)]
struct PendingBuffer(Vec<u8>);

impl PendingBuffer {
    fn is_incomplete_utf8(slice: &[u8]) -> bool {
        if slice.is_empty() || slice[0] < 0x80 {
            return false;
        }
        matches!(
            std::str::from_utf8(slice),
            Err(error) if error.valid_up_to() == 0 && error.error_len().is_none()
        )
    }

    fn is_incomplete_csi(params: &[u8]) -> bool {
        params.len() < 64 && params.iter().all(|&byte| (0x20..=0x3f).contains(&byte))
    }

    fn consume_escape(
        rest: &[u8],
        flush: bool,
        output: &mut Vec<TuiTerminalInput>,
    ) -> Option<usize> {
        if rest.len() == 1 {
            if !flush {
                return None;
            }
            output.push(TuiTerminalInput::Key(TuiKeyEvent::new(TuiKeyCode::Esc)));
            return Some(1);
        }
        if rest[1] == 0x1b {
            output.push(TuiTerminalInput::Key(TuiKeyEvent::new(TuiKeyCode::Esc)));
            return Some(1);
        }
        if rest[1] == b'[' {
            if let Some((event, consumed)) = CsiSequence(&rest[2..]).parse() {
                if let Some(event) = event {
                    output.push(event);
                }
                return Some(2 + consumed);
            }
            if !flush && Self::is_incomplete_csi(&rest[2..]) {
                return None;
            }
        }
        if rest[1] == b'O' {
            if rest.len() == 2 && !flush {
                return None;
            }
            if rest.len() >= 3 {
                if let Some(code) = ByteDecoder(&rest[2..]).parse_ss3() {
                    output.push(TuiTerminalInput::Key(TuiKeyEvent::new(code)));
                }
                return Some(3);
            }
        }
        if !flush && Self::is_incomplete_utf8(&rest[1..]) {
            return None;
        }
        let DecodedUtf8Char(ch, len) = DecodedUtf8Char::from(ByteDecoder(&rest[1..]));
        output.push(TuiTerminalInput::Key(TuiKeyEvent::with_modifiers(
            TuiKeyCode::Char(ch),
            TuiKeyModifiers {
                alt: true,
                ..TuiKeyModifiers::default()
            },
        )));
        Some(1 + len)
    }
}

#[derive(Default)]
pub struct InputParser {
    in_paste: bool,
    paste_buffer: String,
    pending: PendingBuffer,
}

impl InputParser {
    const MAX_PASTE_BYTES: usize = 1024 * 1024;

    pub fn feed(&mut self, bytes: &[u8]) -> Vec<TuiTerminalInput> {
        if self.pending.0.is_empty() {
            return self.consume(bytes, false);
        }
        let mut combined = std::mem::take(&mut self.pending.0);
        combined.extend_from_slice(bytes);
        self.consume(&combined, false)
    }

    pub fn flush_pending(&mut self) -> Vec<TuiTerminalInput> {
        if self.pending.0.is_empty() || self.in_paste {
            return Vec::new();
        }
        let buffered = std::mem::take(&mut self.pending.0);
        self.consume(&buffered, true)
    }

    fn consume(&mut self, bytes: &[u8], flush: bool) -> Vec<TuiTerminalInput> {
        let mut output = Vec::new();
        let mut idx = 0;
        while idx < bytes.len() {
            let rest = &bytes[idx..];
            if self.in_paste {
                if rest.starts_with(b"\x1b[201~") {
                    self.in_paste = false;
                    output.push(TuiTerminalInput::Paste(std::mem::take(
                        &mut self.paste_buffer,
                    )));
                    idx += 6;
                    continue;
                }
                if !flush
                    && ((rest.len() < 6 && b"\x1b[201~".starts_with(rest))
                        || PendingBuffer::is_incomplete_utf8(rest))
                {
                    self.pending.0.extend_from_slice(rest);
                    break;
                }
                let DecodedUtf8Char(ch, len) = DecodedUtf8Char::from(ByteDecoder(rest));
                if self.paste_buffer.len() + ch.len_utf8() > Self::MAX_PASTE_BYTES {
                    self.in_paste = false;
                    output.push(TuiTerminalInput::Paste(std::mem::take(
                        &mut self.paste_buffer,
                    )));
                    continue;
                }
                self.paste_buffer.push(ch);
                idx += len;
                continue;
            }
            if rest.starts_with(b"\x1b[200~") {
                self.in_paste = true;
                self.paste_buffer.clear();
                idx += 6;
                continue;
            }
            if !flush && rest.len() < 6 && b"\x1b[200~".starts_with(rest) {
                self.pending.0.extend_from_slice(rest);
                break;
            }
            if rest[0] == 0x1b {
                match PendingBuffer::consume_escape(rest, flush, &mut output) {
                    Some(consumed) => {
                        idx += consumed;
                        continue;
                    }
                    None => {
                        self.pending.0.extend_from_slice(rest);
                        break;
                    }
                }
            }
            if !flush && PendingBuffer::is_incomplete_utf8(rest) {
                self.pending.0.extend_from_slice(rest);
                break;
            }
            let (event, consumed) = ByteDecoder(rest).parse_plain_byte();
            output.push(event);
            idx += consumed;
        }
        output
    }
}

#[derive(Clone, Copy)]
struct ByteDecoder<'a>(&'a [u8]);

impl ByteDecoder<'_> {
    fn parse_plain_byte(self) -> (TuiTerminalInput, usize) {
        let slice = self.0;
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
                let DecodedUtf8Char(ch, len) = DecodedUtf8Char::from(self);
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

    fn parse_ss3(self) -> Option<TuiKeyCode> {
        match *self.0.first()? {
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
}

struct DecodedUtf8Char(char, usize);

impl From<ByteDecoder<'_>> for DecodedUtf8Char {
    fn from(input: ByteDecoder<'_>) -> Self {
        let slice = input.0;
        match std::str::from_utf8(slice) {
            Ok(valid) => valid
                .chars()
                .next()
                .map(|ch| Self(ch, ch.len_utf8()))
                .unwrap_or(Self('\u{FFFD}', 1)),
            Err(error) => {
                if error.valid_up_to() > 0 {
                    let valid = &slice[..error.valid_up_to()];
                    if let Ok(text) = std::str::from_utf8(valid)
                        && let Some(ch) = text.chars().next()
                    {
                        return Self(ch, ch.len_utf8());
                    }
                }
                Self('\u{FFFD}', error.error_len().unwrap_or(1))
            }
        }
    }
}

#[derive(Clone, Copy)]
struct CsiSequence<'a>(&'a [u8]);

impl CsiSequence<'_> {
    fn parse(self) -> Option<(Option<TuiTerminalInput>, usize)> {
        let slice = self.0;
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
                Self::parse_sgr_mouse(mouse, final_byte == b'M').map(TuiTerminalInput::Mouse),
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
            return Some((
                CsiKeyParams(params)
                    .parse_kitty_key()
                    .map(TuiTerminalInput::Key),
                consumed,
            ));
        }
        let event = CsiKeyParams(params)
            .parse_legacy_csi_key(final_byte)
            .map(TuiTerminalInput::Key);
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
}

#[derive(Clone, Copy)]
struct CsiKeyParams<'a>(&'a str);

impl CsiKeyParams<'_> {
    fn parse_kitty_key(self) -> Option<TuiKeyEvent> {
        let mut parts = self.0.split(';');
        let codepoint = parts.next()?.split(':').next()?.parse::<u32>().ok()?;
        let CsiModEvent(mod_field, event_type) = CsiModEvent::from(parts.next());
        if event_type == 3 {
            return None;
        }
        let modifiers = TuiKeyModifiers::from(CsiModifierParam(mod_field));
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
        let mut event = TuiKeyEvent::with_modifiers(code, modifiers);
        event.repeat = event_type == 2;
        Some(event)
    }

    fn parse_legacy_csi_key(self, final_byte: u8) -> Option<TuiKeyEvent> {
        let mod_part = self.0.split(';').nth(1);
        let CsiModEvent(mod_field, event_type) = CsiModEvent::from(mod_part);
        if event_type == 3 {
            return None;
        }
        let modifiers = if mod_part.is_some() {
            TuiKeyModifiers::from(CsiModifierParam(mod_field))
        } else {
            TuiKeyModifiers::default()
        };
        let code = match final_byte {
            b'A' => TuiKeyCode::Up,
            b'B' => TuiKeyCode::Down,
            b'C' => TuiKeyCode::Right,
            b'D' => TuiKeyCode::Left,
            b'H' => TuiKeyCode::Home,
            b'F' => TuiKeyCode::End,
            b'Z' => TuiKeyCode::BackTab,
            b'~' => match self.0.split(';').next()?.parse::<u16>().ok()? {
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
        let mut event = TuiKeyEvent::with_modifiers(code, modifiers);
        event.repeat = event_type == 2;
        Some(event)
    }
}

struct CsiModEvent(u16, u8);

impl From<Option<&str>> for CsiModEvent {
    fn from(param: Option<&str>) -> Self {
        let Some(param) = param else {
            return Self(1, 1);
        };
        let mut subparts = param.split(':');
        let mod_field = subparts
            .next()
            .and_then(|value| value.parse::<u16>().ok())
            .unwrap_or(1);
        let event_type = subparts
            .next()
            .and_then(|value| value.parse::<u8>().ok())
            .unwrap_or(1);
        Self(mod_field, event_type)
    }
}

struct CsiModifierParam(u16);

impl From<CsiModifierParam> for TuiKeyModifiers {
    fn from(value: CsiModifierParam) -> Self {
        let bits = value.0.saturating_sub(1);
        Self {
            shift: (bits & 1) != 0,
            alt: (bits & 2) != 0,
            ctrl: (bits & 4) != 0,
            super_key: (bits & 8) != 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unterminated_paste_caps_memory_and_recovers_key_parsing() {
        let mut parser = InputParser::default();
        let mut payload = Vec::with_capacity(6 + InputParser::MAX_PASTE_BYTES + 2);
        payload.extend_from_slice(b"\x1b[200~");
        payload.resize(6 + InputParser::MAX_PASTE_BYTES, b'a');
        payload.extend_from_slice(b"bc");
        let events = parser.feed(&payload);
        assert_eq!(events.len(), 3);
        match &events[0] {
            TuiTerminalInput::Paste(text) => assert_eq!(text.len(), InputParser::MAX_PASTE_BYTES),
            other => panic!("expected Paste, got {other:?}"),
        }
        assert_eq!(
            events[1],
            TuiTerminalInput::Key(TuiKeyEvent::new(TuiKeyCode::Char('b')))
        );
        assert_eq!(
            events[2],
            TuiTerminalInput::Key(TuiKeyEvent::new(TuiKeyCode::Char('c')))
        );
    }

    #[test]
    fn unknown_ss3_sequences_are_consumed_without_leaking_trailing_byte() {
        let mut parser = InputParser::default();
        assert!(parser.feed(b"\x1bOZ").is_empty());
        assert_eq!(
            parser.feed(b"\x1bOMx"),
            vec![TuiTerminalInput::Key(TuiKeyEvent::new(TuiKeyCode::Char(
                'x'
            )))]
        );
        assert!(parser.feed(b"\x1bO").is_empty());
        assert_eq!(
            parser.flush_pending(),
            vec![TuiTerminalInput::Key(TuiKeyEvent::with_modifiers(
                TuiKeyCode::Char('O'),
                TuiKeyModifiers {
                    alt: true,
                    ..TuiKeyModifiers::default()
                }
            ))]
        );
    }

    #[test]
    fn kitty_key_release_events_are_ignored_and_repeats_marked() {
        let mut parser = InputParser::default();
        assert!(parser.feed(b"\x1b[97;1:3u").is_empty());
        assert!(parser.feed(b"\x1b[1;1:3A").is_empty());

        let repeated = parser.feed(b"\x1b[97;1:2u\x1b[1;1:2B");
        assert_eq!(repeated.len(), 2);
        assert_eq!(
            repeated[0],
            TuiTerminalInput::Key(TuiKeyEvent {
                code: TuiKeyCode::Char('a'),
                modifiers: TuiKeyModifiers::default(),
                repeat: true,
            })
        );
        assert_eq!(
            repeated[1],
            TuiTerminalInput::Key(TuiKeyEvent {
                code: TuiKeyCode::Down,
                modifiers: TuiKeyModifiers::default(),
                repeat: true,
            })
        );
    }
}
