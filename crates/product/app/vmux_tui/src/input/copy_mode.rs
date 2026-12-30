use std::mem;

use bevy_ecs::prelude::Component;
use vmux_api::protocol::CopyModeKey;

use super::{CsiInput, RawKeyInput};
use crate::framework::{TuiKeyCode, TuiKeyEvent};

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

impl From<TuiCopyModePromptKind> for TuiCopyModePrompt {
    fn from(kind: TuiCopyModePromptKind) -> Self {
        Self {
            kind,
            input: String::new(),
        }
    }
}

impl CopyModeParserState {
    pub(crate) fn reset(&mut self) {
        self.pending = None;
        self.count = None;
        self.prompt = None;
    }

    pub(crate) fn parse_bytes(&mut self, bytes: &[u8]) -> Option<(Vec<CopyModeKey>, usize)> {
        if let Some(prompt) = self.prompt.as_mut() {
            let DecodedCopyToken { token, consumed } =
                DecodedCopyToken::try_from((prompt, bytes)).ok()?;
            if let CopyToken::PromptResult { key, close } = token {
                if close {
                    self.prompt = None;
                }
                return Some((key.into_iter().collect(), consumed));
            }
            return None;
        }
        let DecodedCopyToken { token, consumed } = DecodedCopyToken::try_from(bytes).ok()?;
        let key = if let Some(pending) = self.pending.take() {
            match (pending, token) {
                (TuiCopyModePending::G, CopyToken::Char('g')) => CopyModeKey::Top,
                (TuiCopyModePending::G, CopyToken::Char('_')) => CopyModeKey::LastNonBlank,
                (TuiCopyModePending::G, CopyToken::Char('e')) => CopyModeKey::WordEndBackward,
                (TuiCopyModePending::G, CopyToken::Char('E')) => CopyModeKey::BigWordEndBackward,
                (TuiCopyModePending::FindForward, CopyToken::Char(c)) => {
                    CopyModeKey::FindForward(c)
                }
                (TuiCopyModePending::FindBackward, CopyToken::Char(c)) => {
                    CopyModeKey::FindBackward(c)
                }
                (TuiCopyModePending::TillForward, CopyToken::Char(c)) => {
                    CopyModeKey::TillForward(c)
                }
                (TuiCopyModePending::TillBackward, CopyToken::Char(c)) => {
                    CopyModeKey::TillBackward(c)
                }
                _ => {
                    self.count = None;
                    return Some((Vec::new(), consumed));
                }
            }
        } else {
            if let CopyToken::Char(ch) = token
                && let Some(digit) = ch.to_digit(10).map(|d| d as u16)
                && (digit != 0 || self.count.is_some())
            {
                let current = self.count.unwrap_or(0);
                self.count = Some(current.saturating_mul(10).saturating_add(digit).min(999));
                return Some((Vec::new(), consumed));
            }
            match token {
                CopyToken::Char(ch @ ('g' | 'f' | 'F' | 't' | 'T')) => {
                    self.pending = Some(match ch {
                        'g' => TuiCopyModePending::G,
                        'f' => TuiCopyModePending::FindForward,
                        'F' => TuiCopyModePending::FindBackward,
                        't' => TuiCopyModePending::TillForward,
                        _ => TuiCopyModePending::TillBackward,
                    });
                    return Some((Vec::new(), consumed));
                }
                CopyToken::Char(ch @ ('/' | '?' | ':')) => {
                    self.count = None;
                    self.prompt = Some(TuiCopyModePrompt::from(match ch {
                        '/' => TuiCopyModePromptKind::SearchForward,
                        '?' => TuiCopyModePromptKind::SearchBackward,
                        _ => TuiCopyModePromptKind::GotoLine,
                    }));
                    return Some((Vec::new(), consumed));
                }
                other => CopyModeKey::try_from(other).ok()?,
            }
        };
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
        Some((vec![key; repeat as usize], consumed))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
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
    PromptResult {
        key: Option<CopyModeKey>,
        close: bool,
    },
}

struct DecodedCopyToken {
    token: CopyToken,
    consumed: usize,
}

impl TryFrom<(&mut TuiCopyModePrompt, &[u8])> for DecodedCopyToken {
    type Error = ();

    fn try_from((prompt, bytes): (&mut TuiCopyModePrompt, &[u8])) -> Result<Self, Self::Error> {
        let (event, consumed) =
            Option::<(TuiKeyEvent, usize)>::from(RawKeyInput(bytes)).ok_or(())?;
        let (key, close) = match event.code {
            TuiKeyCode::Esc => (None, true),
            TuiKeyCode::Enter => {
                let text = mem::take(&mut prompt.input);
                let key = match prompt.kind {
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
                (key, true)
            }
            TuiKeyCode::Backspace => {
                prompt.input.pop();
                (None, false)
            }
            _ if event.ctrl && event.ch == Some('c') => (None, true),
            _ if event.ctrl && event.ch == Some('u') => {
                prompt.input.clear();
                (None, false)
            }
            _ if !event.ctrl && !event.alt => {
                if let Some(ch) = event.ch
                    && !ch.is_control()
                {
                    prompt.input.push(ch);
                }
                (None, false)
            }
            _ => (None, false),
        };
        Ok(Self {
            token: CopyToken::PromptResult { key, close },
            consumed,
        })
    }
}

impl TryFrom<&[u8]> for DecodedCopyToken {
    type Error = ();

    fn try_from(bytes: &[u8]) -> Result<Self, Self::Error> {
        if let Some((cp, mods, consumed)) = Option::<(u32, u32, usize)>::from(CsiInput(bytes)) {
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
                let (event, consumed) =
                    Option::<(TuiKeyEvent, usize)>::from(RawKeyInput(bytes)).ok_or(())?;
                (CopyToken::Char(event.ch.ok_or(())?), consumed)
            }
        };
        Ok(Self { token, consumed })
    }
}

impl TryFrom<CopyToken> for CopyModeKey {
    type Error = ();

    fn try_from(token: CopyToken) -> Result<Self, Self::Error> {
        match token {
            CopyToken::Up => Ok(Self::Up),
            CopyToken::Down => Ok(Self::Down),
            CopyToken::Left => Ok(Self::Left),
            CopyToken::Right => Ok(Self::Right),
            CopyToken::Home => Ok(Self::LineStart),
            CopyToken::End => Ok(Self::LineEnd),
            CopyToken::PageUp => Ok(Self::PageUp),
            CopyToken::PageDown => Ok(Self::PageDown),
            CopyToken::Esc => Ok(Self::Exit),
            CopyToken::Enter => Ok(Self::Copy),
            CopyToken::Ctrl(b'c') => Ok(Self::Exit),
            CopyToken::Ctrl(b'u' | b'b') => Ok(Self::PageUp),
            CopyToken::Ctrl(b'd' | b'f') => Ok(Self::PageDown),
            CopyToken::Ctrl(b'e') => Ok(Self::Down),
            CopyToken::Ctrl(b'y') => Ok(Self::Up),
            CopyToken::Ctrl(b'v') => Ok(Self::ToggleBlockSelection),
            CopyToken::Char('q') => Ok(Self::Exit),
            CopyToken::Char('y') => Ok(Self::Copy),
            CopyToken::Char('v' | ' ') => Ok(Self::StartSelection),
            CopyToken::Char('V') => Ok(Self::StartLineSelection),
            CopyToken::Char('o') => Ok(Self::SwapSelectionEnds),
            CopyToken::Char('h') => Ok(Self::Left),
            CopyToken::Char('j') => Ok(Self::Down),
            CopyToken::Char('k') => Ok(Self::Up),
            CopyToken::Char('l') => Ok(Self::Right),
            CopyToken::Char('0') => Ok(Self::LineStart),
            CopyToken::Char('$') => Ok(Self::LineEnd),
            CopyToken::Char('^') => Ok(Self::FirstNonBlank),
            CopyToken::Char('w') => Ok(Self::WordForward),
            CopyToken::Char('W') => Ok(Self::BigWordForward),
            CopyToken::Char('b') => Ok(Self::WordBackward),
            CopyToken::Char('B') => Ok(Self::BigWordBackward),
            CopyToken::Char('e') => Ok(Self::WordEndForward),
            CopyToken::Char('E') => Ok(Self::BigWordEndForward),
            CopyToken::Char('G') => Ok(Self::Bottom),
            CopyToken::Char('H') => Ok(Self::ScreenTop),
            CopyToken::Char('M') => Ok(Self::ScreenMiddle),
            CopyToken::Char('L') => Ok(Self::ScreenBottom),
            CopyToken::Char('{') => Ok(Self::PrevParagraph),
            CopyToken::Char('}') => Ok(Self::NextParagraph),
            CopyToken::Char(';') => Ok(Self::RepeatFind),
            CopyToken::Char(',') => Ok(Self::RepeatFindReverse),
            CopyToken::Char('n') => Ok(Self::SearchNext),
            CopyToken::Char('N') => Ok(Self::SearchPrev),
            _ => Err(()),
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
