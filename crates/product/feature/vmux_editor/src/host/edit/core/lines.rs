use super::*;

impl EditCoreItem<'_, '_> {
    pub(crate) fn join_lines(
        &mut self,
        count: usize,
        spaces: bool,
    ) -> (bool, Option<RegisterValue>) {
        let mut text_changed = false;
        for _ in 0..count.max(2) - 1 {
            let BufferCoords(line, _) = (&self.buffer, self.primary().head).into();
            if line + 1 >= self.buffer.rope.len_lines().max(1) {
                break;
            }
            let start = LineStart::from((&self.buffer, line)).0;
            let end = start + LineLength::from((&self.buffer, line)).0;
            let next = LineStart::from((&self.buffer, line + 1)).0;
            let next_len = LineLength::from((&self.buffer, line + 1)).0;
            let mut skip = 0;
            while skip < next_len {
                let c = self.buffer.rope.char(next + skip);
                if c == ' ' || c == '\t' {
                    skip += 1;
                } else {
                    break;
                }
            }
            if !text_changed {
                self.checkpoint(Group::Other);
            }
            self.buf_remove(end..next + skip);
            if spaces
                && end > start
                && end < self.buffer.rope.len_chars()
                && self.buffer.rope.char(end) != '\n'
                && self.buffer.rope.char(end) != ')'
                && self.buffer.rope.char(end - 1) != ' '
            {
                self.buf_insert(end, " ");
            }
            self.set_caret(end);
            text_changed = true;
        }
        (text_changed, None)
    }

    pub(crate) fn open_line(&mut self, above: bool) -> (bool, Option<RegisterValue>) {
        let head = self.primary().head;
        let BufferCoords(line, _) = (&self.buffer, head).into();
        let indent = self.line_indent(line);
        self.checkpoint(Group::Other);
        self.mode.value = EditMode::Insert;
        if above {
            let at = LineStart::from((&self.buffer, line)).0;
            self.buf_insert(at, &format!("{indent}\n"));
            self.set_caret(at + indent.chars().count());
        } else {
            let at =
                LineStart::from((&self.buffer, line)).0 + LineLength::from((&self.buffer, line)).0;
            self.buf_insert(at, &format!("\n{indent}"));
            self.set_caret(at + 1 + indent.chars().count());
        }
        (true, None)
    }
}
