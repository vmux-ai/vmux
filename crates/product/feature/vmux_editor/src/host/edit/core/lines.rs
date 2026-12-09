use super::*;

impl EditCoreItem<'_, '_> {
    pub(crate) fn join_lines(
        &mut self,
        count: usize,
        spaces: bool,
    ) -> (bool, Option<RegisterValue>) {
        let mut text_changed = false;
        for _ in 0..count.max(2) - 1 {
            let (line, _) = crate::host::edit::buffer::TextBufferOps(&self.buffer)
                .char_to_coords(self.primary().head);
            if line + 1 >= crate::host::edit::buffer::TextBufferOps(&self.buffer).len_lines() {
                break;
            }
            let start = crate::host::edit::buffer::TextBufferOps(&self.buffer).line_to_char(line);
            let end =
                start + crate::host::edit::buffer::TextBufferOps(&self.buffer).line_len_chars(line);
            let next =
                crate::host::edit::buffer::TextBufferOps(&self.buffer).line_to_char(line + 1);
            let next_len =
                crate::host::edit::buffer::TextBufferOps(&self.buffer).line_len_chars(line + 1);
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
                && end < crate::host::edit::buffer::TextBufferOps(&self.buffer).len_chars()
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
        let (line, _) = crate::host::edit::buffer::TextBufferOps(&self.buffer).char_to_coords(head);
        let indent = self.line_indent(line);
        self.checkpoint(Group::Other);
        self.mode.value = EditMode::Insert;
        if above {
            let at = crate::host::edit::buffer::TextBufferOps(&self.buffer).line_to_char(line);
            self.buf_insert(at, &format!("{indent}\n"));
            self.set_caret(at + indent.chars().count());
        } else {
            let at = crate::host::edit::buffer::TextBufferOps(&self.buffer).line_to_char(line)
                + crate::host::edit::buffer::TextBufferOps(&self.buffer).line_len_chars(line);
            self.buf_insert(at, &format!("\n{indent}"));
            self.set_caret(at + 1 + indent.chars().count());
        }
        (true, None)
    }
}
