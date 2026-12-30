use super::history::CheckpointRecorded;
use super::*;
use crate::host::editing::document::{TextInserted, TextOvertyped, TextPasted, TextReplaced};

#[derive(Clone, Copy)]
struct TranslatedCaret(usize);

impl From<(&str, &str, usize)> for TranslatedCaret {
    fn from((old, new, caret): (&str, &str, usize)) -> Self {
        let old = old.chars().collect::<Vec<_>>();
        let new = new.chars().collect::<Vec<_>>();
        let prefix = old
            .iter()
            .zip(&new)
            .take_while(|(left, right)| left == right)
            .count();
        if caret <= prefix {
            return Self(caret.min(new.len()));
        }
        let suffix = old[prefix..]
            .iter()
            .rev()
            .zip(new[prefix..].iter().rev())
            .take_while(|(left, right)| left == right)
            .count();
        let old_suffix = old.len().saturating_sub(suffix);
        let new_suffix = new.len().saturating_sub(suffix);
        if caret >= old_suffix {
            return Self((new_suffix + caret.saturating_sub(old_suffix)).min(new.len()));
        }
        Self(
            (prefix
                + caret
                    .saturating_sub(prefix)
                    .min(new_suffix.saturating_sub(prefix)))
            .min(new.len()),
        )
    }
}

pub(super) struct TransformedCase(pub(super) String);

impl From<(&str, Operator)> for TransformedCase {
    fn from((src, operator): (&str, Operator)) -> Self {
        Self(
            src.chars()
                .map(|c| match operator {
                    Operator::Upper => c.to_uppercase().next().unwrap_or(c),
                    Operator::Lower => c.to_lowercase().next().unwrap_or(c),
                    _ if c.is_uppercase() => c.to_lowercase().next().unwrap_or(c),
                    _ => c.to_uppercase().next().unwrap_or(c),
                })
                .collect(),
        )
    }
}

#[derive(Clone, Copy)]
struct InsertedText(bool);

impl From<(&mut EditCoreItem<'_, '_>, &str)> for InsertedText {
    fn from((core, text): (&mut EditCoreItem<'_, '_>, &str)) -> Self {
        let _ = CheckpointRecorded::from((&mut *core, Group::Insert));
        if !core.primary().is_empty() {
            let r = core.primary().range();
            core.buf_remove(r.clone());
            core.set_caret(r.start);
        }
        let at = core.primary().head;
        core.buf_insert(at, text);
        core.set_caret(at + text.chars().count());
        Self(true)
    }
}

impl From<(&mut EditCoreItem<'_, '_>, &str)> for TextInserted {
    fn from((core, text): (&mut EditCoreItem<'_, '_>, &str)) -> Self {
        Self(InsertedText::from((core, text)).0)
    }
}

impl From<(&mut EditCoreItem<'_, '_>, &str)> for TextOvertyped {
    fn from((core, text): (&mut EditCoreItem<'_, '_>, &str)) -> Self {
        let _ = CheckpointRecorded::from((&mut *core, Group::Insert));
        for ch in text.chars() {
            let at = core.primary().head;
            let line_end = core.resolve_motion(at, Motion::LineEnd);
            if at < line_end {
                let covered = CharAt::from((&core.buffer.rope, at)).0;
                core.memory().replaced.push(covered);
                core.buf_remove(at..at + 1);
            } else {
                core.memory().replaced.push(None);
            }
            core.buf_insert(at, &ch.to_string());
            core.set_caret(at + 1);
        }
        Self((true, None))
    }
}

impl From<(&mut EditCoreItem<'_, '_>, &str)> for TextReplaced {
    fn from((core, text): (&mut EditCoreItem<'_, '_>, &str)) -> Self {
        let caret = core.primary().head;
        let next_caret =
            TranslatedCaret::from((core.buffer.rope.to_string().as_str(), text, caret)).0;
        let _ = CheckpointRecorded::from((&mut *core, Group::Other));
        core.buffer.rope = Rope::from(text);
        core.navigation.marks.clear();
        core.carets.selections.truncate(1);
        core.carets.active = 0;
        core.set_caret(next_caret);
        Self(true)
    }
}

impl From<(&mut EditCoreItem<'_, '_>, &str)> for TextPasted {
    fn from((core, text): (&mut EditCoreItem<'_, '_>, &str)) -> Self {
        core.break_group();
        let changed = InsertedText::from((&mut *core, text)).0;
        core.break_group();
        Self(changed)
    }
}

#[cfg(test)]
impl EditCoreItem<'_, '_> {
    pub(super) fn translated_caret_after_replace(old: &str, new: &str, caret: usize) -> usize {
        TranslatedCaret::from((old, new, caret)).0
    }

    pub(super) fn insert_text(&mut self, text: &str) -> bool {
        InsertedText::from((self, text)).0
    }
}
