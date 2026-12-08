use super::*;

impl EditCoreItem<'_, '_> {
    pub(crate) fn set_mark(&mut self, name: char) -> (bool, Option<RegisterValue>) {
        let head = self.primary().head;
        self.navigation.marks.insert(name, head);
        (false, None)
    }

    pub(crate) fn goto_mark(
        &mut self,
        name: char,
        linewise: bool,
    ) -> (bool, Option<RegisterValue>) {
        if let Some(&at) = self.navigation.marks.get(&name) {
            let at = at.min(crate::host::edit::buffer::TextBufferOps(&self.buffer).len_chars());
            self.push_jump();
            let target = if linewise {
                self.first_non_blank(at)
            } else {
                at
            };
            if self.mode.value.is_visual() {
                self.set_head(target);
            } else {
                self.set_caret(target);
            }
        }
        (false, None)
    }

    pub(crate) fn jump_list(&mut self, back: bool, count: usize) -> (bool, Option<RegisterValue>) {
        self.jump(back, count);
        (false, None)
    }

    pub(crate) fn change_list(
        &mut self,
        back: bool,
        count: usize,
    ) -> (bool, Option<RegisterValue>) {
        if !self.navigation.changes.is_empty() {
            let last = self.navigation.changes.len() - 1;
            self.navigation.change_index = if back {
                self.navigation.change_index.saturating_sub(count.max(1))
            } else {
                (self.navigation.change_index + count.max(1)).min(last)
            };
            let at = self.navigation.changes[self.navigation.change_index.min(last)];
            self.set_caret(
                at.min(crate::host::edit::buffer::TextBufferOps(&self.buffer).len_chars()),
            );
        }
        (false, None)
    }

    pub(super) fn push_jump(&mut self) {
        let at = self.primary().head;
        let index = self.navigation.jump_index;
        self.navigation.jumps.truncate(index);
        if self.navigation.jumps.last() == Some(&at) {
            return;
        }
        self.navigation.jumps.push(at);
        self.navigation.jump_index = self.navigation.jumps.len();
    }

    pub(super) fn jump(&mut self, back: bool, count: usize) {
        let here = self.primary().head;
        for _ in 0..count.max(1) {
            if back {
                if self.navigation.jump_index == 0 {
                    break;
                }
                if self.navigation.jump_index == self.navigation.jumps.len() {
                    self.navigation.jumps.push(here);
                }
                self.navigation.jump_index -= 1;
            } else {
                if self.navigation.jump_index + 1 >= self.navigation.jumps.len() {
                    break;
                }
                self.navigation.jump_index += 1;
            }
        }
        if let Some(&at) = self.navigation.jumps.get(self.navigation.jump_index) {
            self.set_caret(
                at.min(crate::host::edit::buffer::TextBufferOps(&self.buffer).len_chars()),
            );
        }
    }
}
