use std::mem;

use bevy_ecs::prelude::Component;
use vmux_api::protocol::CopyModeKey;

use super::{CsiInput, RawKeyInput};
use crate::framework::TuiKeyCode;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TuiCopyModePending {
    G,
    FindForward,
    FindBackward,
    TillForward,
    TillBackward,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TuiCopyModePromptKind {
    SearchForward,
    SearchBackward,
    GotoLine,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TuiCopyModePrompt {
    pub(crate) kind: TuiCopyModePromptKind,
    pub(crate) input: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct CopyModeParserState {
    pub(crate) pending: Option<TuiCopyModePending>,
    pub(crate) count: Option<u16>,
    pub(crate) prompt: Option<TuiCopyModePrompt>,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct TuiCopyModeState {
    pub(crate) parser: CopyModeParserState,
}

impl CopyModeParserState {
    pub(crate) fn reset(&mut self) {
        self.pending = None;
        self.count = None;
        self.prompt = None;
    }

    pub(crate) fn parse_bytes(&mut self, bytes: &[u8]) -> Option<(Vec<CopyModeKey>, usize)> {
        if let Some(prompt) = self.prompt.as_mut() {
            let (result, close, consumed) = prompt.apply_bytes(bytes)?;
            if close {
                self.prompt = None;
            }
            return Some((result.into_iter().collect(), consumed));
        }
        let DecodedCopyToken { token, consumed } = DecodedCopyToken::try_from(bytes).ok()?;
        if let Some(pending) = self.pending.take() {
            if let Some(key) = pending.resolve(token) {
                return Some((self.repeat_key(key), consumed));
            }
            self.count = None;
            return Some((Vec::new(), consumed));
        }
        if let CopyToken::Char(ch) = token
            && let Some(digit) = ch.to_digit(10).map(|d| d as u16)
            && (digit != 0 || self.count.is_some())
        {
            let current = self.count.unwrap_or(0);
            self.count = Some(current.saturating_mul(10).saturating_add(digit).min(999));
            return Some((Vec::new(), consumed));
        }
        if self.begin_prefix_or_prompt(token) {
            return Some((Vec::new(), consumed));
        }
        let key = token.direct_key()?;
        Some((self.repeat_key(key), consumed))
    }

    fn begin_prefix_or_prompt(&mut self, token: CopyToken) -> bool {
        match token {
            CopyToken::Char('g') => self.pending = Some(TuiCopyModePending::G),
            CopyToken::Char('f') => self.pending = Some(TuiCopyModePending::FindForward),
            CopyToken::Char('F') => self.pending = Some(TuiCopyModePending::FindBackward),
            CopyToken::Char('t') => self.pending = Some(TuiCopyModePending::TillForward),
            CopyToken::Char('T') => self.pending = Some(TuiCopyModePending::TillBackward),
            CopyToken::Char('/') => {
                self.count = None;
                self.prompt = Some(TuiCopyModePrompt::new(TuiCopyModePromptKind::SearchForward));
            }
            CopyToken::Char('?') => {
                self.count = None;
                self.prompt = Some(TuiCopyModePrompt::new(
                    TuiCopyModePromptKind::SearchBackward,
                ));
            }
            CopyToken::Char(':') => {
                self.count = None;
                self.prompt = Some(TuiCopyModePrompt::new(TuiCopyModePromptKind::GotoLine));
            }
            _ => return false,
        }
        true
    }

    fn repeat_key(&mut self, key: CopyModeKey) -> Vec<CopyModeKey> {
        let repeatable = !matches!(
            key,
            CopyModeKey::StartSelection
                | CopyModeKey::StartLineSelection
                | CopyModeKey::ToggleBlockSelection
                | CopyModeKey::SearchForward(_)
                | CopyModeKey::SearchBackward(_)
                | CopyModeKey::GotoLine(_)
                | CopyModeKey::Copy
                | CopyModeKey::Exit
        );
        let repeat = if repeatable {
            self.count.take().unwrap_or(1)
        } else {
            self.count = None;
            1
        };
        vec![key; repeat as usize]
    }
}

impl TuiCopyModePending {
    fn resolve(self, token: CopyToken) -> Option<CopyModeKey> {
        match (self, token) {
            (Self::G, CopyToken::Char('g')) => Some(CopyModeKey::Top),
            (Self::G, CopyToken::Char('_')) => Some(CopyModeKey::LastNonBlank),
            (Self::G, CopyToken::Char('e')) => Some(CopyModeKey::WordEndBackward),
            (Self::G, CopyToken::Char('E')) => Some(CopyModeKey::BigWordEndBackward),
            (Self::FindForward, CopyToken::Char(ch)) => Some(CopyModeKey::FindForward(ch)),
            (Self::FindBackward, CopyToken::Char(ch)) => Some(CopyModeKey::FindBackward(ch)),
            (Self::TillForward, CopyToken::Char(ch)) => Some(CopyModeKey::TillForward(ch)),
            (Self::TillBackward, CopyToken::Char(ch)) => Some(CopyModeKey::TillBackward(ch)),
            _ => None,
        }
    }
}

impl TuiCopyModePrompt {
    fn new(kind: TuiCopyModePromptKind) -> Self {
        Self {
            kind,
            input: String::new(),
        }
    }

    fn apply_bytes(&mut self, bytes: &[u8]) -> Option<(Option<CopyModeKey>, bool, usize)> {
        let (event, consumed) = RawKeyInput(bytes).parse()?;
        match event.code {
            TuiKeyCode::Esc => Some((None, true, consumed)),
            TuiKeyCode::Enter => {
                let text = mem::take(&mut self.input);
                let key = match self.kind {
                    TuiCopyModePromptKind::SearchForward => {
                        (!text.is_empty()).then_some(CopyModeKey::SearchForward(text))
                    }
                    TuiCopyModePromptKind::SearchBackward => {
                        (!text.is_empty()).then_some(CopyModeKey::SearchBackward(text))
                    }
                    TuiCopyModePromptKind::GotoLine => {
                        text.trim().parse::<u32>().ok().map(CopyModeKey::GotoLine)
                    }
                };
                Some((key, true, consumed))
            }
            TuiKeyCode::Backspace => {
                self.input.pop();
                Some((None, false, consumed))
            }
            _ if event.ctrl && event.ch == Some('c') => Some((None, true, consumed)),
            _ if event.ctrl && event.ch == Some('u') => {
                self.input.clear();
                Some((None, false, consumed))
            }
            _ if !event.ctrl && !event.alt => {
                if let Some(ch) = event.ch
                    && !ch.is_control()
                {
                    self.input.push(ch);
                }
                Some((None, false, consumed))
            }
            _ => Some((None, false, consumed)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CopyToken {
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Esc,
    Enter,
    Ctrl(u8),
    Char(char),
}

struct DecodedCopyToken {
    token: CopyToken,
    consumed: usize,
}

impl TryFrom<&[u8]> for DecodedCopyToken {
    type Error = ();

    fn try_from(bytes: &[u8]) -> Result<Self, Self::Error> {
        if let Some((cp, mods, consumed)) = CsiInput(bytes).parse_csi_u() {
            let ctrl = (mods & 4) != 0;
            let alt = (mods & 2) != 0;
            let super_key = (mods & 8) != 0;
            if alt || super_key {
                return Err(());
            }
            let shift = (mods & 1) != 0;
            if ctrl {
                let byte = u8::try_from(cp).map_err(|_| ())?;
                return Ok(Self {
                    token: CopyToken::Ctrl(byte.to_ascii_lowercase()),
                    consumed,
                });
            }
            if cp == 0x1b {
                return Ok(Self {
                    token: CopyToken::Esc,
                    consumed,
                });
            }
            if cp == 0x0d || cp == 0x0a {
                return Ok(Self {
                    token: CopyToken::Enter,
                    consumed,
                });
            }
            let mut ch = char::from_u32(cp).ok_or(())?;
            if shift && ch.is_ascii_lowercase() {
                ch = ch.to_ascii_uppercase();
            }
            return Ok(Self {
                token: CopyToken::Char(ch),
                consumed,
            });
        }
        let (token, consumed) = match bytes {
            [0x1b, b'[' | b'O', b'A', ..] => (CopyToken::Up, 3),
            [0x1b, b'[' | b'O', b'B', ..] => (CopyToken::Down, 3),
            [0x1b, b'[' | b'O', b'C', ..] => (CopyToken::Right, 3),
            [0x1b, b'[' | b'O', b'D', ..] => (CopyToken::Left, 3),
            [0x1b, b'[' | b'O', b'H', ..] => (CopyToken::Home, 3),
            [0x1b, b'[' | b'O', b'F', ..] => (CopyToken::End, 3),
            [0x1b, b'[', b'5', b'~', ..] => (CopyToken::PageUp, 4),
            [0x1b, b'[', b'6', b'~', ..] => (CopyToken::PageDown, 4),
            [0x1b] => (CopyToken::Esc, 1),
            [0x1b, ..] => return Err(()),
            [b'\r' | b'\n', ..] => (CopyToken::Enter, 1),
            [byte @ 0x01..=0x1a, ..] => (CopyToken::Ctrl(b'a' + byte - 1), 1),
            [byte, ..] if *byte < 0x80 => (CopyToken::Char(*byte as char), 1),
            [] => return Err(()),
            _ => {
                let (event, consumed) = RawKeyInput(bytes).parse().ok_or(())?;
                (CopyToken::Char(event.ch.ok_or(())?), consumed)
            }
        };
        Ok(Self { token, consumed })
    }
}

impl CopyToken {
    fn direct_key(self) -> Option<CopyModeKey> {
        match self {
            Self::Up => Some(CopyModeKey::Up),
            Self::Down => Some(CopyModeKey::Down),
            Self::Left => Some(CopyModeKey::Left),
            Self::Right => Some(CopyModeKey::Right),
            Self::Home => Some(CopyModeKey::LineStart),
            Self::End => Some(CopyModeKey::LineEnd),
            Self::PageUp => Some(CopyModeKey::PageUp),
            Self::PageDown => Some(CopyModeKey::PageDown),
            Self::Esc => Some(CopyModeKey::Exit),
            Self::Enter => Some(CopyModeKey::Copy),
            Self::Ctrl(b'c') => Some(CopyModeKey::Exit),
            Self::Ctrl(b'u' | b'b') => Some(CopyModeKey::PageUp),
            Self::Ctrl(b'd' | b'f') => Some(CopyModeKey::PageDown),
            Self::Ctrl(b'e') => Some(CopyModeKey::Down),
            Self::Ctrl(b'y') => Some(CopyModeKey::Up),
            Self::Ctrl(b'v') => Some(CopyModeKey::ToggleBlockSelection),
            Self::Char('q') => Some(CopyModeKey::Exit),
            Self::Char('y') => Some(CopyModeKey::Copy),
            Self::Char('v' | ' ') => Some(CopyModeKey::StartSelection),
            Self::Char('V') => Some(CopyModeKey::StartLineSelection),
            Self::Char('o') => Some(CopyModeKey::SwapSelectionEnds),
            Self::Char('h') => Some(CopyModeKey::Left),
            Self::Char('j') => Some(CopyModeKey::Down),
            Self::Char('k') => Some(CopyModeKey::Up),
            Self::Char('l') => Some(CopyModeKey::Right),
            Self::Char('0') => Some(CopyModeKey::LineStart),
            Self::Char('$') => Some(CopyModeKey::LineEnd),
            Self::Char('^') => Some(CopyModeKey::FirstNonBlank),
            Self::Char('w') => Some(CopyModeKey::WordForward),
            Self::Char('W') => Some(CopyModeKey::BigWordForward),
            Self::Char('b') => Some(CopyModeKey::WordBackward),
            Self::Char('B') => Some(CopyModeKey::BigWordBackward),
            Self::Char('e') => Some(CopyModeKey::WordEndForward),
            Self::Char('E') => Some(CopyModeKey::BigWordEndForward),
            Self::Char('G') => Some(CopyModeKey::Bottom),
            Self::Char('H') => Some(CopyModeKey::ScreenTop),
            Self::Char('M') => Some(CopyModeKey::ScreenMiddle),
            Self::Char('L') => Some(CopyModeKey::ScreenBottom),
            Self::Char('{') => Some(CopyModeKey::PrevParagraph),
            Self::Char('}') => Some(CopyModeKey::NextParagraph),
            Self::Char(';') => Some(CopyModeKey::RepeatFind),
            Self::Char(',') => Some(CopyModeKey::RepeatFindReverse),
            Self::Char('n') => Some(CopyModeKey::SearchNext),
            Self::Char('N') => Some(CopyModeKey::SearchPrev),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed_all(bytes: &[u8], state: &mut CopyModeParserState) -> Vec<CopyModeKey> {
        let mut out = Vec::new();
        let mut idx = 0;
        while idx < bytes.len() {
            if let Some((keys, consumed)) = state.parse_bytes(&bytes[idx..]) {
                out.extend(keys);
                idx += consumed;
            } else {
                idx += 1;
            }
        }
        out
    }

    #[test]
    fn supports_full_vi_parity_counts_g_chords_find_and_ctrl_scroll() {
        let mut state = CopyModeParserState::default();
        assert_eq!(feed_all(b"gg", &mut state), vec![CopyModeKey::Top]);
        assert_eq!(feed_all(b"g_", &mut state), vec![CopyModeKey::LastNonBlank]);
        assert_eq!(
            feed_all(b"ge", &mut state),
            vec![CopyModeKey::WordEndBackward]
        );
        assert_eq!(
            feed_all(b"gE", &mut state),
            vec![CopyModeKey::BigWordEndBackward]
        );
        assert_eq!(
            feed_all(b"fx;,", &mut state),
            vec![
                CopyModeKey::FindForward('x'),
                CopyModeKey::RepeatFind,
                CopyModeKey::RepeatFindReverse,
            ]
        );
        assert_eq!(
            feed_all(b"3j", &mut state),
            vec![CopyModeKey::Down, CopyModeKey::Down, CopyModeKey::Down]
        );
        assert_eq!(
            feed_all(b"\x05\x19\x16", &mut state),
            vec![
                CopyModeKey::Down,
                CopyModeKey::Up,
                CopyModeKey::ToggleBlockSelection,
            ]
        );
    }

    #[test]
    fn supports_search_goto_line_and_kitty_csi_u() {
        let mut state = CopyModeParserState::default();
        assert_eq!(
            feed_all(b"/hello\rnN", &mut state),
            vec![
                CopyModeKey::SearchForward("hello".into()),
                CopyModeKey::SearchNext,
                CopyModeKey::SearchPrev,
            ]
        );
        assert_eq!(
            feed_all(b"?back\r", &mut state),
            vec![CopyModeKey::SearchBackward("back".into())]
        );
        assert_eq!(
            feed_all(b":42\r", &mut state),
            vec![CopyModeKey::GotoLine(42)]
        );
        assert_eq!(
            feed_all(b"\x1b[118;5u", &mut state),
            vec![CopyModeKey::ToggleBlockSelection]
        );
        assert_eq!(
            state.parse_bytes(b"\x1b[13u"),
            Some((vec![CopyModeKey::Copy], 5))
        );
        assert_eq!(
            state.parse_bytes(b"\x1b[27u"),
            Some((vec![CopyModeKey::Exit], 5))
        );
    }
}
