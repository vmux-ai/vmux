use super::*;

impl EditCoreItem<'_, '_> {
    pub(super) fn translated_caret_after_replace(old: &str, new: &str, caret: usize) -> usize {
        let old = old.chars().collect::<Vec<_>>();
        let new = new.chars().collect::<Vec<_>>();
        let prefix = old
            .iter()
            .zip(&new)
            .take_while(|(left, right)| left == right)
            .count();
        if caret <= prefix {
            return caret.min(new.len());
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
            return (new_suffix + caret.saturating_sub(old_suffix)).min(new.len());
        }
        (prefix
            + caret
                .saturating_sub(prefix)
                .min(new_suffix.saturating_sub(prefix)))
        .min(new.len())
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
        (self.insert_text(&t), None)
    }

    pub(crate) fn overtype(&mut self, t: String) -> (bool, Option<RegisterValue>) {
        self.checkpoint(Group::Insert);
        for ch in t.chars() {
            let at = self.primary().head;
            let line_end = self.resolve_motion(at, Motion::LineEnd);
            if at < line_end {
                let covered = self.buffer.rope.char(at);
                self.memory().replaced.push(Some(covered));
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
        let next_caret = Self::translated_caret_after_replace(
            &crate::host::edit::buffer::TextBufferOps(&self.buffer).text(),
            &t,
            caret,
        );
        self.checkpoint(Group::Other);
        let len = crate::host::edit::buffer::TextBufferOps(&self.buffer).len_chars();
        crate::host::edit::buffer::TextBufferMut(&mut self.buffer).remove(0..len);
        crate::host::edit::buffer::TextBufferMut(&mut self.buffer).insert(0, &t);
        self.navigation.marks.clear();
        self.carets.selections.truncate(1);
        self.carets.active = 0;
        self.set_caret(next_caret);
        (true, None)
    }

    pub(crate) fn newline(&mut self) -> (bool, Option<RegisterValue>) {
        (self.insert_text("\n"), None)
    }

    pub(crate) fn tab(&mut self) -> (bool, Option<RegisterValue>) {
        (self.insert_text("\t"), None)
    }

    pub fn paste(&mut self, text: &str) -> bool {
        self.break_group();
        let changed = self.insert_text(text);
        self.break_group();
        changed
    }

    pub(super) fn insert_text(&mut self, text: &str) -> bool {
        self.checkpoint(Group::Insert);
        if !self.primary().is_empty() {
            let r = self.primary().range();
            self.buf_remove(r.clone());
            self.set_caret(r.start);
        }
        let at = self.primary().head;
        self.buf_insert(at, text);
        self.set_caret(at + text.chars().count());
        true
    }
}
