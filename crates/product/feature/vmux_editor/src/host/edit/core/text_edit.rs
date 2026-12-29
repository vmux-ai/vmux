use super::*;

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

struct InsertedText(bool);

impl From<(&mut EditCoreItem<'_, '_>, &str)> for InsertedText {
    fn from((core, text): (&mut EditCoreItem<'_, '_>, &str)) -> Self {
        core.checkpoint(Group::Insert);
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

impl EditCoreItem<'_, '_> {
    #[cfg(test)]
    pub(super) fn translated_caret_after_replace(old: &str, new: &str, caret: usize) -> usize {
        TranslatedCaret::from((old, new, caret)).0
    }

    pub(super) fn transform_case(src: &str, operator: Operator) -> String {
        src.chars()
            .map(|c| match operator {
                Operator::Upper => c.to_uppercase().next().unwrap_or(c),
                Operator::Lower => c.to_lowercase().next().unwrap_or(c),
                _ if c.is_uppercase() => c.to_lowercase().next().unwrap_or(c),
                _ => c.to_uppercase().next().unwrap_or(c),
            })
            .collect()
    }

    pub(crate) fn insert(&mut self, t: String) -> (bool, Option<RegisterValue>) {
        (InsertedText::from((self, t.as_str())).0, None)
    }

    pub(crate) fn overtype(&mut self, t: String) -> (bool, Option<RegisterValue>) {
        self.checkpoint(Group::Insert);
        for ch in t.chars() {
            let at = self.primary().head;
            let line_end = self.resolve_motion(at, Motion::LineEnd);
            if at < line_end {
                let covered = CharAt::from((&self.buffer.rope, at)).0;
                self.memory().replaced.push(covered);
                self.buf_remove(at..at + 1);
            } else {
                self.memory().replaced.push(None);
            }
            self.buf_insert(at, &ch.to_string());
            self.set_caret(at + 1);
        }
        (true, None)
    }

    pub(crate) fn replace(&mut self, t: String) -> (bool, Option<RegisterValue>) {
        let caret = self.primary().head;
        let next_caret =
            TranslatedCaret::from((self.buffer.rope.to_string().as_str(), t.as_str(), caret)).0;
        self.checkpoint(Group::Other);
        self.buffer.rope = Rope::from(t.as_str());
        self.navigation.marks.clear();
        self.carets.selections.truncate(1);
        self.carets.active = 0;
        self.set_caret(next_caret);
        (true, None)
    }

    pub(crate) fn newline(&mut self) -> (bool, Option<RegisterValue>) {
        (InsertedText::from((self, "\n")).0, None)
    }

    pub(crate) fn tab(&mut self) -> (bool, Option<RegisterValue>) {
        (InsertedText::from((self, "\t")).0, None)
    }

    pub fn paste(&mut self, text: &str) -> bool {
        self.break_group();
        let changed = InsertedText::from((&mut *self, text)).0;
        self.break_group();
        changed
    }

    #[cfg(test)]
    pub(super) fn insert_text(&mut self, text: &str) -> bool {
        InsertedText::from((self, text)).0
    }
}
