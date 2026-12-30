use std::collections::VecDeque;
use std::io;
use std::mem;
use std::str;

use crate::tui::input::{
    TuiKeyCode, TuiKeyEvent, TuiKeyModifiers, TuiMouseButton, TuiMouseEvent, TuiMouseKind,
    TuiTerminalInput,
};

#[derive(Default)]
struct PendingBuffer(Vec<u8>);

#[derive(Default)]
pub struct InputParser {
    in_paste: bool,
    paste_buffer: String,
    pending: PendingBuffer,
    events: VecDeque<TuiTerminalInput>,
}

impl InputParser {
    const MAX_PASTE_BYTES: usize = 1024 * 1024;
}

impl io::Write for InputParser {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let parsed = if self.pending.0.is_empty() {
            ParsedInput::from((&mut *self, bytes, false)).0
        } else {
            let mut combined = mem::take(&mut self.pending.0);
            combined.extend_from_slice(bytes);
            ParsedInput::from((&mut *self, combined.as_slice(), false)).0
        };
        self.events.extend(parsed);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.pending.0.is_empty() || self.in_paste {
            return Ok(());
        }
        let buffered = mem::take(&mut self.pending.0);
        let parsed = ParsedInput::from((&mut *self, buffered.as_slice(), true)).0;
        self.events.extend(parsed);
        Ok(())
    }
}

impl Iterator for InputParser {
    type Item = TuiTerminalInput;

    fn next(&mut self) -> Option<Self::Item> {
        self.events.pop_front()
    }
}

struct ParsedInput(Vec<TuiTerminalInput>);

impl From<(&mut InputParser, &[u8], bool)> for ParsedInput {
    fn from((parser, bytes, flush): (&mut InputParser, &[u8], bool)) -> Self {
        let mut output = Vec::new();
        let mut idx = 0;
        while idx < bytes.len() {
            let rest = &bytes[idx..];
            if parser.in_paste {
                if rest.starts_with(b"\x1b[201~") {
                    parser.in_paste = false;
                    output.push(TuiTerminalInput::Paste(mem::take(&mut parser.paste_buffer)));
                    idx += 6;
                    continue;
                }
                if !flush
                    && ((rest.len() < 6 && b"\x1b[201~".starts_with(rest))
                        || bool::from(&ByteDecoder(rest)))
                {
                    parser.pending.0.extend_from_slice(rest);
                    break;
                }
                let DecodedUtf8Char(ch, len) = DecodedUtf8Char::from(ByteDecoder(rest));
                if parser.paste_buffer.len() + ch.len_utf8() > InputParser::MAX_PASTE_BYTES {
                    parser.in_paste = false;
                    output.push(TuiTerminalInput::Paste(mem::take(&mut parser.paste_buffer)));
                    continue;
                }
                parser.paste_buffer.push(ch);
                idx += len;
                continue;
            }
            if rest.starts_with(b"\x1b[200~") {
                parser.in_paste = true;
                parser.paste_buffer.clear();
                idx += 6;
                continue;
            }
            if !flush && rest.len() < 6 && b"\x1b[200~".starts_with(rest) {
                parser.pending.0.extend_from_slice(rest);
                break;
            }
            if rest[0] == 0x1b {
                match EscapeInput::try_from((ByteDecoder(rest), flush)) {
                    Ok(EscapeInput(event, consumed)) => {
                        if let Some(event) = event {
                            output.push(event);
                        }
                        idx += consumed;
                        continue;
                    }
                    Err(()) => {
                        parser.pending.0.extend_from_slice(rest);
                        break;
                    }
                }
            }
            if !flush && bool::from(&ByteDecoder(rest)) {
                parser.pending.0.extend_from_slice(rest);
                break;
            }
            let (event, consumed) = <(TuiTerminalInput, usize)>::from(ByteDecoder(rest));
            output.push(event);
            idx += consumed;
        }
        Self(output)
    }
}

#[derive(Clone, Copy)]
struct ByteDecoder<'a>(&'a [u8]);

impl From<&ByteDecoder<'_>> for bool {
    fn from(input: &ByteDecoder<'_>) -> Self {
        let slice = input.0;
        if slice.is_empty() || slice[0] < 0x80 {
            return false;
        }
        matches!(
            str::from_utf8(slice),
            Err(error) if error.valid_up_to() == 0 && error.error_len().is_none()
        )
    }
}

struct EscapeInput(Option<TuiTerminalInput>, usize);

impl TryFrom<(ByteDecoder<'_>, bool)> for EscapeInput {
    type Error = ();

    fn try_from((input, flush): (ByteDecoder<'_>, bool)) -> Result<Self, Self::Error> {
        let rest = input.0;
        if rest.len() == 1 {
            if !flush {
                return Err(());
            }
            return Ok(Self(
                Some(TuiTerminalInput::Key(TuiKeyEvent::from(TuiKeyCode::Esc))),
                1,
            ));
        }
        if rest[1] == 0x1b {
            return Ok(Self(
                Some(TuiTerminalInput::Key(TuiKeyEvent::from(TuiKeyCode::Esc))),
                1,
            ));
        }
        if rest[1] == b'[' {
            if let Ok((event, consumed)) =
                <(Option<TuiTerminalInput>, usize)>::try_from(CsiSequence(&rest[2..]))
            {
                return Ok(Self(event, 2 + consumed));
            }
            let params = &rest[2..];
            if !flush
                && params.len() < 64
                && params.iter().all(|&byte| (0x20..=0x3f).contains(&byte))
            {
                return Err(());
            }
        }
        if rest[1] == b'O' {
            if rest.len() == 2 && !flush {
                return Err(());
            }
            if rest.len() >= 3 {
                let event = TuiKeyCode::try_from(ByteDecoder(&rest[2..]))
                    .ok()
                    .map(|code| TuiTerminalInput::Key(TuiKeyEvent::from(code)));
                return Ok(Self(event, 3));
            }
        }
        if !flush && bool::from(&ByteDecoder(&rest[1..])) {
            return Err(());
        }
        let DecodedUtf8Char(ch, len) = DecodedUtf8Char::from(ByteDecoder(&rest[1..]));
        Ok(Self(
            Some(TuiTerminalInput::Key(TuiKeyEvent::from((
                TuiKeyCode::Char(ch),
                TuiKeyModifiers {
                    alt: true,
                    ..TuiKeyModifiers::default()
                },
            )))),
            1 + len,
        ))
    }
}

impl From<ByteDecoder<'_>> for (TuiTerminalInput, usize) {
    fn from(input: ByteDecoder<'_>) -> Self {
        let slice = input.0;
        match slice[0] {
            b'\r' | b'\n' => (
                TuiTerminalInput::Key(TuiKeyEvent::from(TuiKeyCode::Enter)),
                1,
            ),
            b'\t' => (TuiTerminalInput::Key(TuiKeyEvent::from(TuiKeyCode::Tab)), 1),
            0x7f | 0x08 => (
                TuiTerminalInput::Key(TuiKeyEvent::from(TuiKeyCode::Backspace)),
                1,
            ),
            1..=26 => {
                let ch = (b'a' + (slice[0] - 1)) as char;
                (
                    TuiTerminalInput::Key(TuiKeyEvent::from((
                        TuiKeyCode::Char(ch),
                        TuiKeyModifiers {
                            ctrl: true,
                            ..TuiKeyModifiers::default()
                        },
                    ))),
                    1,
                )
            }
            _ => {
                let DecodedUtf8Char(ch, len) = DecodedUtf8Char::from(input);
                let shift = ch.is_ascii_uppercase();
                (
                    TuiTerminalInput::Key(TuiKeyEvent::from((
                        TuiKeyCode::Char(ch),
                        TuiKeyModifiers {
                            shift,
                            ..TuiKeyModifiers::default()
                        },
                    ))),
                    len,
                )
            }
        }
    }
}

impl TryFrom<ByteDecoder<'_>> for TuiKeyCode {
    type Error = ();

    fn try_from(input: ByteDecoder<'_>) -> Result<Self, Self::Error> {
        match *input.0.first().ok_or(())? {
            b'A' => Ok(Self::Up),
            b'B' => Ok(Self::Down),
            b'C' => Ok(Self::Right),
            b'D' => Ok(Self::Left),
            b'H' => Ok(Self::Home),
            b'F' => Ok(Self::End),
            b'P' => Ok(Self::Function(1)),
            b'Q' => Ok(Self::Function(2)),
            b'R' => Ok(Self::Function(3)),
            b'S' => Ok(Self::Function(4)),
            _ => Err(()),
        }
    }
}

struct DecodedUtf8Char(char, usize);

impl From<ByteDecoder<'_>> for DecodedUtf8Char {
    fn from(input: ByteDecoder<'_>) -> Self {
        let slice = input.0;
        match str::from_utf8(slice) {
            Ok(valid) => valid
                .chars()
                .next()
                .map(|ch| Self(ch, ch.len_utf8()))
                .unwrap_or(Self('\u{FFFD}', 1)),
            Err(error) => {
                if error.valid_up_to() > 0 {
                    let valid = &slice[..error.valid_up_to()];
                    if let Ok(text) = str::from_utf8(valid)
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

impl TryFrom<CsiSequence<'_>> for (Option<TuiTerminalInput>, usize) {
    type Error = ();

    fn try_from(input: CsiSequence<'_>) -> Result<Self, Self::Error> {
        let slice = input.0;
        let end = slice
            .iter()
            .position(|&byte| (0x40..=0x7e).contains(&byte))
            .ok_or(())?;
        let final_byte = slice[end];
        let params = str::from_utf8(&slice[..end]).map_err(|_| ())?;
        let consumed = end + 1;
        if let Some(mouse) = params.strip_prefix('<')
            && matches!(final_byte, b'M' | b'm')
        {
            return Ok((
                TuiMouseEvent::try_from((CsiKeyParams(mouse), final_byte == b'M'))
                    .ok()
                    .map(TuiTerminalInput::Mouse),
                consumed,
            ));
        }
        if final_byte == b'I' && params.is_empty() {
            return Ok((Some(TuiTerminalInput::FocusGained), consumed));
        }
        if final_byte == b'O' && params.is_empty() {
            return Ok((Some(TuiTerminalInput::FocusLost), consumed));
        }
        if final_byte == b'u' {
            return Ok((
                TuiKeyEvent::try_from(CsiKeyParams(params))
                    .ok()
                    .map(TuiTerminalInput::Key),
                consumed,
            ));
        }
        let event = TuiKeyEvent::try_from((CsiKeyParams(params), final_byte))
            .ok()
            .map(TuiTerminalInput::Key);
        Ok((event, consumed))
    }
}

#[derive(Clone, Copy)]
struct CsiKeyParams<'a>(&'a str);

impl TryFrom<(CsiKeyParams<'_>, bool)> for TuiMouseEvent {
    type Error = ();

    fn try_from((params, pressed): (CsiKeyParams<'_>, bool)) -> Result<Self, Self::Error> {
        let mut parts = params.0.split(';');
        let code = parts.next().ok_or(())?.parse::<u16>().map_err(|_| ())?;
        let col = parts
            .next()
            .ok_or(())?
            .parse::<u16>()
            .map_err(|_| ())?
            .saturating_sub(1);
        let row = parts
            .next()
            .ok_or(())?
            .parse::<u16>()
            .map_err(|_| ())?
            .saturating_sub(1);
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
        Ok(Self {
            kind,
            col,
            row,
            modifiers,
        })
    }
}

impl TryFrom<CsiKeyParams<'_>> for TuiKeyEvent {
    type Error = ();

    fn try_from(params: CsiKeyParams<'_>) -> Result<Self, Self::Error> {
        let mut parts = params.0.split(';');
        let codepoint = parts
            .next()
            .ok_or(())?
            .split(':')
            .next()
            .ok_or(())?
            .parse::<u32>()
            .map_err(|_| ())?;
        let CsiModEvent(mod_field, event_type) = CsiModEvent::from(parts.next());
        if event_type == 3 {
            return Err(());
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
            value => TuiKeyCode::Char(char::from_u32(value).ok_or(())?),
        };
        let mut event = Self::from((code, modifiers));
        event.repeat = event_type == 2;
        Ok(event)
    }
}

impl TryFrom<(CsiKeyParams<'_>, u8)> for TuiKeyEvent {
    type Error = ();

    fn try_from((params, final_byte): (CsiKeyParams<'_>, u8)) -> Result<Self, Self::Error> {
        let mod_part = params.0.split(';').nth(1);
        let CsiModEvent(mod_field, event_type) = CsiModEvent::from(mod_part);
        if event_type == 3 {
            return Err(());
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
            b'~' => match params
                .0
                .split(';')
                .next()
                .ok_or(())?
                .parse::<u16>()
                .map_err(|_| ())?
            {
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
                _ => return Err(()),
            },
            _ => return Err(()),
        };
        let mut event = Self::from((code, modifiers));
        event.repeat = event_type == 2;
        Ok(event)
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
    use std::io::Write;

    use super::*;

    fn feed(parser: &mut InputParser, bytes: &[u8]) -> Vec<TuiTerminalInput> {
        parser.write_all(bytes).unwrap();
        parser.collect()
    }

    fn flush(parser: &mut InputParser) -> Vec<TuiTerminalInput> {
        parser.flush().unwrap();
        parser.collect()
    }

    #[test]
    fn unterminated_paste_caps_memory_and_recovers_key_parsing() {
        let mut parser = InputParser::default();
        let mut payload = Vec::with_capacity(6 + InputParser::MAX_PASTE_BYTES + 2);
        payload.extend_from_slice(b"\x1b[200~");
        payload.resize(6 + InputParser::MAX_PASTE_BYTES, b'a');
        payload.extend_from_slice(b"bc");
        let events = feed(&mut parser, &payload);
        assert_eq!(events.len(), 3);
        match &events[0] {
            TuiTerminalInput::Paste(text) => assert_eq!(text.len(), InputParser::MAX_PASTE_BYTES),
            other => panic!("expected Paste, got {other:?}"),
        }
        assert_eq!(
            events[1],
            TuiTerminalInput::Key(TuiKeyEvent::from(TuiKeyCode::Char('b')))
        );
        assert_eq!(
            events[2],
            TuiTerminalInput::Key(TuiKeyEvent::from(TuiKeyCode::Char('c')))
        );
    }

    #[test]
    fn unknown_ss3_sequences_are_consumed_without_leaking_trailing_byte() {
        let mut parser = InputParser::default();
        assert!(feed(&mut parser, b"\x1bOZ").is_empty());
        assert_eq!(
            feed(&mut parser, b"\x1bOMx"),
            vec![TuiTerminalInput::Key(TuiKeyEvent::from(TuiKeyCode::Char(
                'x'
            )))]
        );
        assert!(feed(&mut parser, b"\x1bO").is_empty());
        assert_eq!(
            flush(&mut parser),
            vec![TuiTerminalInput::Key(TuiKeyEvent::from((
                TuiKeyCode::Char('O'),
                TuiKeyModifiers {
                    alt: true,
                    ..TuiKeyModifiers::default()
                }
            )))]
        );
    }

    #[test]
    fn kitty_key_release_events_are_ignored_and_repeats_marked() {
        let mut parser = InputParser::default();
        assert!(feed(&mut parser, b"\x1b[97;1:3u").is_empty());
        assert!(feed(&mut parser, b"\x1b[1;1:3A").is_empty());

        let repeated = feed(&mut parser, b"\x1b[97;1:2u\x1b[1;1:2B");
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
