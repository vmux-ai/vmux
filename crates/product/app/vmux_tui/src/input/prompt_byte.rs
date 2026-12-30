use std::mem;

use crate::framework::TuiKeyEvent;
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

impl From<PromptKeyParser<'_>> for Option<(PromptKey, usize)> {
    fn from(input: PromptKeyParser<'_>) -> Self {
        let bytes = input.0;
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
        if let Some((byte, consumed)) = Option::<(u8, usize)>::from(CsiInput(bytes)) {
            return PromptKey::try_from(byte).ok().map(|key| (key, consumed));
        }
        if Option::<usize>::from(CsiInput(bytes)).is_some() || matches!(bytes, [0x1b, b'O', _, ..])
        {
            return None;
        }
        if let Some(&first) = bytes.first()
            && first < 0x80
        {
            return PromptKey::try_from(first).ok().map(|key| (key, 1));
        }
        if let Some((event, consumed)) = Option::<(TuiKeyEvent, usize)>::from(RawKeyInput(bytes)) {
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
    pub(super) key: PromptKey,
}

impl From<PromptBufferEdit<'_>> for () {
    fn from(edit: PromptBufferEdit<'_>) {
        let key = edit.key;
        let byte_at = |text: &str, char_idx: usize| {
            text.char_indices()
                .nth(char_idx)
                .map_or(text.len(), |(idx, _)| idx)
        };
        let char_len = edit.input.chars().count();
        *edit.cursor = (*edit.cursor).min(char_len);
        let mut edited = false;
        match key {
            PromptKey::Left => *edit.cursor = edit.cursor.saturating_sub(1),
            PromptKey::Right => *edit.cursor = (*edit.cursor + 1).min(char_len),
            PromptKey::Home => *edit.cursor = 0,
            PromptKey::End => *edit.cursor = char_len,
            PromptKey::Backspace if *edit.cursor > 0 => {
                let start = byte_at(edit.input, *edit.cursor - 1);
                let end = byte_at(edit.input, *edit.cursor);
                edit.input.replace_range(start..end, "");
                *edit.cursor -= 1;
                edited = true;
            }
            PromptKey::Delete if *edit.cursor < char_len => {
                let start = byte_at(edit.input, *edit.cursor);
                let end = byte_at(edit.input, *edit.cursor + 1);
                edit.input.replace_range(start..end, "");
                edited = true;
            }
            PromptKey::KillBefore if *edit.cursor > 0 => {
                let end = byte_at(edit.input, *edit.cursor);
                edit.input.replace_range(..end, "");
                *edit.cursor = 0;
                edited = true;
            }
            PromptKey::KillAfter if *edit.cursor < char_len => {
                let start = byte_at(edit.input, *edit.cursor);
                edit.input.truncate(start);
                edited = true;
            }
            PromptKey::KillWord => {
                let chars: Vec<char> = edit.input.chars().collect();
                let mut next = (*edit.cursor).min(chars.len());
                while next > 0 && chars[next - 1].is_whitespace() {
                    next -= 1;
                }
                while next > 0 && !chars[next - 1].is_whitespace() {
                    next -= 1;
                }
                let start = byte_at(edit.input, next);
                let end = byte_at(edit.input, *edit.cursor);
                if start < end {
                    edit.input.replace_range(start..end, "");
                    *edit.cursor = next;
                }
                edited = true;
            }
            PromptKey::HistoryPrev | PromptKey::HistoryNext => <()>::from(PromptHistoryBrowse {
                input: edit.input,
                cursor: edit.cursor,
                history: edit.history,
                history_index: edit.history_index,
                completions: edit.completions,
                draft: edit.draft,
                error: edit.error,
                notice: edit.notice,
                older: matches!(key, PromptKey::HistoryPrev),
            }),
            PromptKey::CompleteNext | PromptKey::CompletePrev => <()>::from(PromptCompleter {
                input: edit.input,
                cursor: edit.cursor,
                completions: edit.completions,
                error: edit.error,
                notice: edit.notice,
                reverse: matches!(key, PromptKey::CompletePrev),
            }),
            PromptKey::Insert(ch) => {
                let byte_idx = byte_at(edit.input, *edit.cursor);
                edit.input.insert(byte_idx, ch);
                *edit.cursor += 1;
                edited = true;
            }
            _ => {}
        }
        if edited {
            *edit.error = None;
            *edit.notice = None;
            *edit.history_index = None;
            *edit.completions = Vec::from(TuiPromptTokens(edit.input));
        }
    }
}

pub(super) struct PromptHistoryLog<'a>(pub(super) &'a mut Vec<String>, pub(super) &'a str);

impl From<PromptHistoryLog<'_>> for () {
    fn from(PromptHistoryLog(entries, raw): PromptHistoryLog<'_>) {
        let trimmed = raw.trim();
        if trimmed.is_empty() || entries.last().map(String::as_str) == Some(trimmed) {
            return;
        }
        entries.push(trimmed.to_string());
        if entries.len() > 200 {
            let excess = entries.len() - 200;
            entries.drain(..excess);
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
    older: bool,
}

impl From<PromptHistoryBrowse<'_>> for () {
    fn from(browse: PromptHistoryBrowse<'_>) {
        if browse.history.is_empty() {
            return;
        }
        if browse.older {
            let next = match *browse.history_index {
                None => {
                    *browse.draft = browse.input.clone();
                    browse.history.len() - 1
                }
                Some(0) => 0,
                Some(idx) => idx - 1,
            };
            *browse.history_index = Some(next);
            *browse.input = browse.history[next].clone();
        } else {
            let Some(idx) = *browse.history_index else {
                return;
            };
            if idx + 1 < browse.history.len() {
                *browse.history_index = Some(idx + 1);
                *browse.input = browse.history[idx + 1].clone();
            } else {
                *browse.history_index = None;
                *browse.input = mem::take(browse.draft);
            }
        }
        *browse.cursor = browse.input.chars().count();
        *browse.error = None;
        *browse.notice = None;
        *browse.completions = Vec::from(TuiPromptTokens(browse.input));
    }
}

struct PromptCompleter<'a> {
    input: &'a mut String,
    cursor: &'a mut usize,
    completions: &'a mut Vec<String>,
    error: &'a mut Option<String>,
    notice: &'a mut Option<String>,
    reverse: bool,
}

impl From<PromptCompleter<'_>> for () {
    fn from(completer: PromptCompleter<'_>) {
        if completer.input.contains(char::is_whitespace) {
            return;
        }
        let candidates = if completer.completions.is_empty() {
            Vec::from(TuiPromptTokens(completer.input))
        } else {
            completer.completions.clone()
        };
        if candidates.is_empty() {
            return;
        }
        *completer.completions = candidates.clone();
        if candidates.len() == 1 {
            *completer.input = format!("{} ", candidates[0]);
            *completer.cursor = completer.input.chars().count();
            completer.completions.clear();
            *completer.error = None;
            *completer.notice = None;
            return;
        }
        let mut lcp = candidates[0].clone();
        for item in &candidates[1..] {
            lcp = lcp
                .chars()
                .zip(item.chars())
                .take_while(|(a, b)| a == b)
                .map(|(a, _)| a)
                .collect();
            if lcp.is_empty() {
                break;
            }
        }
        if lcp.len() > completer.input.len() && !candidates.iter().any(|c| c == completer.input) {
            *completer.input = lcp;
            *completer.cursor = completer.input.chars().count();
            *completer.error = None;
            *completer.notice = None;
            return;
        }
        let current_idx = candidates.iter().position(|c| c == completer.input);
        let next_idx = match (current_idx, completer.reverse) {
            (None, false) => 0,
            (None, true) => candidates.len() - 1,
            (Some(idx), false) => (idx + 1) % candidates.len(),
            (Some(idx), true) => (idx + candidates.len() - 1) % candidates.len(),
        };
        *completer.input = candidates[next_idx].clone();
        *completer.cursor = completer.input.chars().count();
        *completer.error = None;
        *completer.notice = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::CommandPromptModal;

    fn apply(prompt: &mut CommandPromptModal, key: PromptKey) {
        () = <()>::from(PromptBufferEdit {
            input: &mut prompt.input,
            cursor: &mut prompt.cursor,
            history: &prompt.history,
            history_index: &mut prompt.history_index,
            completions: &mut prompt.completions,
            draft: &mut prompt.draft,
            error: &mut prompt.error,
            notice: &mut prompt.notice,
            key,
        });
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
        let parse = |bytes| Option::<(PromptKey, usize)>::from(PromptKeyParser(bytes));
        assert_eq!(parse(b"\x1b[D"), Some((PromptKey::Left, 3)));
        assert_eq!(parse(b"\x1b[C"), Some((PromptKey::Right, 3)));
        assert_eq!(parse(b"\x1b[A"), Some((PromptKey::HistoryPrev, 3)));
        assert_eq!(parse(b"\x1b[B"), Some((PromptKey::HistoryNext, 3)));
        assert_eq!(parse(b"\x1b[H"), Some((PromptKey::Home, 3)));
        assert_eq!(parse(b"\x1b[F"), Some((PromptKey::End, 3)));
        assert_eq!(parse(b"\x1b[3~"), Some((PromptKey::Delete, 4)));
        assert_eq!(parse(b"\x01"), Some((PromptKey::Home, 1)));
        assert_eq!(parse(b"\x05"), Some((PromptKey::End, 1)));
        assert_eq!(parse(b"\x17"), Some((PromptKey::KillWord, 1)));
        assert_eq!(parse(b"\x15"), Some((PromptKey::KillBefore, 1)));
        assert_eq!(parse(b"\x10"), Some((PromptKey::HistoryPrev, 1)));
        assert_eq!(parse(b"\x0e"), Some((PromptKey::HistoryNext, 1)));
        assert_eq!(parse(b"\t"), Some((PromptKey::CompleteNext, 1)));
    }
}
