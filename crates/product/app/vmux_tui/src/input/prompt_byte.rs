use std::mem;

use crate::input::{CsiInput, RawKeyInput};

use super::command_parse::TuiPromptTokens;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PromptKey {
    Cancel,
    Submit,
    Backspace,
    Delete,
    Left,
    Right,
    Home,
    End,
    KillBefore,
    KillAfter,
    KillWord,
    HistoryPrev,
    HistoryNext,
    CompleteNext,
    CompletePrev,
    Insert(char),
}

impl TryFrom<u8> for PromptKey {
    type Error = ();

    fn try_from(byte: u8) -> Result<Self, Self::Error> {
        match byte {
            0x1b | 0x03 => Ok(Self::Cancel),
            b'\r' | b'\n' => Ok(Self::Submit),
            0x7f | 0x08 => Ok(Self::Backspace),
            0x01 => Ok(Self::Home),
            0x05 => Ok(Self::End),
            0x0b => Ok(Self::KillAfter),
            0x0e => Ok(Self::HistoryNext),
            0x10 => Ok(Self::HistoryPrev),
            0x15 => Ok(Self::KillBefore),
            0x17 => Ok(Self::KillWord),
            0x09 => Ok(Self::CompleteNext),
            0x20..=0x7e => Ok(Self::Insert(byte as char)),
            _ => Err(()),
        }
    }
}

pub(super) struct PromptKeyParser<'a>(pub(super) &'a [u8]);

impl PromptKeyParser<'_> {
    pub(super) fn parse(self) -> Option<(PromptKey, usize)> {
        let bytes = self.0;
        match bytes {
            [0x1b, b'[' | b'O', b'A', ..] => return Some((PromptKey::HistoryPrev, 3)),
            [0x1b, b'[' | b'O', b'B', ..] => return Some((PromptKey::HistoryNext, 3)),
            [0x1b, b'[' | b'O', b'C', ..] => return Some((PromptKey::Right, 3)),
            [0x1b, b'[' | b'O', b'D', ..] => return Some((PromptKey::Left, 3)),
            [0x1b, b'[' | b'O', b'H', ..] => return Some((PromptKey::Home, 3)),
            [0x1b, b'[' | b'O', b'F', ..] => return Some((PromptKey::End, 3)),
            [0x1b, b'[', b'1' | b'7', b'~', ..] => return Some((PromptKey::Home, 4)),
            [0x1b, b'[', b'4' | b'8', b'~', ..] => return Some((PromptKey::End, 4)),
            [0x1b, b'[', b'3', b'~', ..] => return Some((PromptKey::Delete, 4)),
            [0x1b, b'[', b'Z', ..] => return Some((PromptKey::CompletePrev, 3)),
            _ => {}
        }
        if let Some((byte, consumed)) = CsiInput(bytes).modal_byte() {
            return PromptKey::try_from(byte).ok().map(|key| (key, consumed));
        }
        if CsiInput(bytes).csi_len().is_some() || matches!(bytes, [0x1b, b'O', _, ..]) {
            return None;
        }
        if let Some(&first) = bytes.first()
            && first < 0x80
        {
            return PromptKey::try_from(first).ok().map(|key| (key, 1));
        }
        if let Some((event, consumed)) = RawKeyInput(bytes).parse() {
            return event.ch.map(|ch| (PromptKey::Insert(ch), consumed));
        }
        None
    }
}

pub(super) struct PromptBufferEdit<'a> {
    pub(super) input: &'a mut String,
    pub(super) cursor: &'a mut usize,
    pub(super) history: &'a [String],
    pub(super) history_index: &'a mut Option<usize>,
    pub(super) completions: &'a mut Vec<String>,
    pub(super) draft: &'a mut String,
    pub(super) error: &'a mut Option<String>,
    pub(super) notice: &'a mut Option<String>,
}

impl PromptBufferEdit<'_> {
    pub(super) fn apply(mut self, key: PromptKey) {
        let char_len = self.input.chars().count();
        *self.cursor = (*self.cursor).min(char_len);
        match key {
            PromptKey::Left => *self.cursor = self.cursor.saturating_sub(1),
            PromptKey::Right => *self.cursor = (*self.cursor + 1).min(char_len),
            PromptKey::Home => *self.cursor = 0,
            PromptKey::End => *self.cursor = char_len,
            PromptKey::Backspace if *self.cursor > 0 => {
                let start = Self::char_to_byte(self.input, *self.cursor - 1);
                let end = Self::char_to_byte(self.input, *self.cursor);
                self.input.replace_range(start..end, "");
                *self.cursor -= 1;
                self.reset_after_edit();
            }
            PromptKey::Delete if *self.cursor < char_len => {
                let start = Self::char_to_byte(self.input, *self.cursor);
                let end = Self::char_to_byte(self.input, *self.cursor + 1);
                self.input.replace_range(start..end, "");
                self.reset_after_edit();
            }
            PromptKey::KillBefore if *self.cursor > 0 => {
                let end = Self::char_to_byte(self.input, *self.cursor);
                self.input.replace_range(..end, "");
                *self.cursor = 0;
                self.reset_after_edit();
            }
            PromptKey::KillAfter if *self.cursor < char_len => {
                let start = Self::char_to_byte(self.input, *self.cursor);
                self.input.truncate(start);
                self.reset_after_edit();
            }
            PromptKey::KillWord => {
                self.kill_word();
                self.reset_after_edit();
            }
            PromptKey::HistoryPrev | PromptKey::HistoryNext => PromptHistoryBrowse {
                input: self.input,
                cursor: self.cursor,
                history: self.history,
                history_index: self.history_index,
                completions: self.completions,
                draft: self.draft,
                error: self.error,
                notice: self.notice,
            }
            .step(matches!(key, PromptKey::HistoryPrev)),
            PromptKey::CompleteNext | PromptKey::CompletePrev => {
                PromptCompleter {
                    input: self.input,
                    cursor: self.cursor,
                    completions: self.completions,
                    error: self.error,
                    notice: self.notice,
                }
                .apply(matches!(key, PromptKey::CompletePrev));
            }
            PromptKey::Insert(ch) => {
                let byte_idx = Self::char_to_byte(self.input, *self.cursor);
                self.input.insert(byte_idx, ch);
                *self.cursor += 1;
                self.reset_after_edit();
            }
            _ => {}
        }
    }

    fn reset_after_edit(&mut self) {
        *self.error = None;
        *self.notice = None;
        *self.history_index = None;
        *self.completions = TuiPromptTokens(self.input).complete();
    }

    fn char_to_byte(text: &str, char_idx: usize) -> usize {
        text.char_indices()
            .nth(char_idx)
            .map_or(text.len(), |(idx, _)| idx)
    }

    fn kill_word(&mut self) {
        let chars: Vec<char> = self.input.chars().collect();
        let mut next = (*self.cursor).min(chars.len());
        while next > 0 && chars[next - 1].is_whitespace() {
            next -= 1;
        }
        while next > 0 && !chars[next - 1].is_whitespace() {
            next -= 1;
        }
        let start = Self::char_to_byte(self.input, next);
        let end = Self::char_to_byte(self.input, *self.cursor);
        if start < end {
            self.input.replace_range(start..end, "");
            *self.cursor = next;
        }
    }
}

pub(super) struct PromptHistoryLog<'a>(pub(super) &'a mut Vec<String>);

impl PromptHistoryLog<'_> {
    pub(super) fn record(self, raw: &str) {
        let trimmed = raw.trim();
        if trimmed.is_empty() || self.0.last().map(String::as_str) == Some(trimmed) {
            return;
        }
        self.0.push(trimmed.to_string());
        if self.0.len() > 200 {
            let excess = self.0.len() - 200;
            self.0.drain(..excess);
        }
    }
}

struct PromptHistoryBrowse<'a> {
    input: &'a mut String,
    cursor: &'a mut usize,
    history: &'a [String],
    history_index: &'a mut Option<usize>,
    completions: &'a mut Vec<String>,
    draft: &'a mut String,
    error: &'a mut Option<String>,
    notice: &'a mut Option<String>,
}

impl PromptHistoryBrowse<'_> {
    fn step(self, older: bool) {
        if self.history.is_empty() {
            return;
        }
        if older {
            let next = match *self.history_index {
                None => {
                    *self.draft = self.input.clone();
                    self.history.len() - 1
                }
                Some(0) => 0,
                Some(idx) => idx - 1,
            };
            *self.history_index = Some(next);
            *self.input = self.history[next].clone();
        } else {
            let Some(idx) = *self.history_index else {
                return;
            };
            if idx + 1 < self.history.len() {
                *self.history_index = Some(idx + 1);
                *self.input = self.history[idx + 1].clone();
            } else {
                *self.history_index = None;
                *self.input = mem::take(self.draft);
            }
        }
        *self.cursor = self.input.chars().count();
        *self.error = None;
        *self.notice = None;
        *self.completions = TuiPromptTokens(self.input).complete();
    }
}

struct PromptCompleter<'a> {
    input: &'a mut String,
    cursor: &'a mut usize,
    completions: &'a mut Vec<String>,
    error: &'a mut Option<String>,
    notice: &'a mut Option<String>,
}

impl PromptCompleter<'_> {
    fn apply(self, reverse: bool) {
        if self.input.contains(char::is_whitespace) {
            return;
        }
        let candidates = if self.completions.is_empty() {
            TuiPromptTokens(self.input).complete()
        } else {
            self.completions.clone()
        };
        if candidates.is_empty() {
            return;
        }
        *self.completions = candidates.clone();
        if candidates.len() == 1 {
            *self.input = format!("{} ", candidates[0]);
            *self.cursor = self.input.chars().count();
            self.completions.clear();
            *self.error = None;
            *self.notice = None;
            return;
        }
        let lcp = Self::longest_common_prefix(&candidates);
        if lcp.len() > self.input.len() && !candidates.iter().any(|c| c == self.input) {
            *self.input = lcp;
            *self.cursor = self.input.chars().count();
            *self.error = None;
            *self.notice = None;
            return;
        }
        let current_idx = candidates.iter().position(|c| c == self.input);
        let next_idx = match (current_idx, reverse) {
            (None, false) => 0,
            (None, true) => candidates.len() - 1,
            (Some(idx), false) => (idx + 1) % candidates.len(),
            (Some(idx), true) => (idx + candidates.len() - 1) % candidates.len(),
        };
        *self.input = candidates[next_idx].clone();
        *self.cursor = self.input.chars().count();
        *self.error = None;
        *self.notice = None;
    }

    fn longest_common_prefix(items: &[String]) -> String {
        let Some(first) = items.first() else {
            return String::new();
        };
        let mut prefix = first.clone();
        for item in &items[1..] {
            prefix = prefix
                .chars()
                .zip(item.chars())
                .take_while(|(a, b)| a == b)
                .map(|(a, _)| a)
                .collect();
            if prefix.is_empty() {
                break;
            }
        }
        prefix
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::CommandPromptModal;

    fn apply(prompt: &mut CommandPromptModal, key: PromptKey) {
        PromptBufferEdit {
            input: &mut prompt.input,
            cursor: &mut prompt.cursor,
            history: &prompt.history,
            history_index: &mut prompt.history_index,
            completions: &mut prompt.completions,
            draft: &mut prompt.draft,
            error: &mut prompt.error,
            notice: &mut prompt.notice,
        }
        .apply(key);
    }

    #[test]
    fn line_editing_history_and_tab_completion_mutate_prompt_state() {
        let mut prompt = CommandPromptModal {
            history: vec!["rename-window one".into(), "set layout.pane.gap 8".into()],
            ..Default::default()
        };
        for ch in "hello world".chars() {
            apply(&mut prompt, PromptKey::Insert(ch));
        }
        assert_eq!(prompt.input, "hello world");
        assert_eq!(prompt.cursor, 11);

        apply(&mut prompt, PromptKey::Home);
        assert_eq!(prompt.cursor, 0);
        apply(&mut prompt, PromptKey::Right);
        apply(&mut prompt, PromptKey::Delete);
        assert_eq!(prompt.input, "hllo world");
        assert_eq!(prompt.cursor, 1);

        apply(&mut prompt, PromptKey::End);
        apply(&mut prompt, PromptKey::KillWord);
        assert_eq!(prompt.input, "hllo ");
        assert_eq!(prompt.cursor, 5);

        apply(&mut prompt, PromptKey::KillBefore);
        assert_eq!(prompt.input, "");
        assert_eq!(prompt.cursor, 0);

        apply(&mut prompt, PromptKey::HistoryPrev);
        assert_eq!(prompt.input, "set layout.pane.gap 8");
        assert_eq!(prompt.history_index, Some(1));

        apply(&mut prompt, PromptKey::HistoryPrev);
        assert_eq!(prompt.input, "rename-window one");
        assert_eq!(prompt.history_index, Some(0));

        apply(&mut prompt, PromptKey::HistoryNext);
        assert_eq!(prompt.input, "set layout.pane.gap 8");
        apply(&mut prompt, PromptKey::HistoryNext);
        assert_eq!(prompt.input, "");
        assert_eq!(prompt.history_index, None);

        for ch in "ren".chars() {
            apply(&mut prompt, PromptKey::Insert(ch));
        }
        assert!(prompt.completions.contains(&"rename-window".to_string()));
        apply(&mut prompt, PromptKey::CompleteNext);
        assert_eq!(prompt.input, "rename");
        apply(&mut prompt, PromptKey::CompleteNext);
        assert_eq!(prompt.input, "rename-session");
    }

    #[test]
    fn decodes_escape_and_control_editing_sequences() {
        assert_eq!(
            PromptKeyParser(b"\x1b[D").parse(),
            Some((PromptKey::Left, 3))
        );
        assert_eq!(
            PromptKeyParser(b"\x1b[C").parse(),
            Some((PromptKey::Right, 3))
        );
        assert_eq!(
            PromptKeyParser(b"\x1b[A").parse(),
            Some((PromptKey::HistoryPrev, 3))
        );
        assert_eq!(
            PromptKeyParser(b"\x1b[B").parse(),
            Some((PromptKey::HistoryNext, 3))
        );
        assert_eq!(
            PromptKeyParser(b"\x1b[H").parse(),
            Some((PromptKey::Home, 3))
        );
        assert_eq!(
            PromptKeyParser(b"\x1b[F").parse(),
            Some((PromptKey::End, 3))
        );
        assert_eq!(
            PromptKeyParser(b"\x1b[3~").parse(),
            Some((PromptKey::Delete, 4))
        );
        assert_eq!(PromptKeyParser(b"\x01").parse(), Some((PromptKey::Home, 1)));
        assert_eq!(PromptKeyParser(b"\x05").parse(), Some((PromptKey::End, 1)));
        assert_eq!(
            PromptKeyParser(b"\x17").parse(),
            Some((PromptKey::KillWord, 1))
        );
        assert_eq!(
            PromptKeyParser(b"\x15").parse(),
            Some((PromptKey::KillBefore, 1))
        );
        assert_eq!(
            PromptKeyParser(b"\x10").parse(),
            Some((PromptKey::HistoryPrev, 1))
        );
        assert_eq!(
            PromptKeyParser(b"\x0e").parse(),
            Some((PromptKey::HistoryNext, 1))
        );
        assert_eq!(
            PromptKeyParser(b"\t").parse(),
            Some((PromptKey::CompleteNext, 1))
        );
    }
}
