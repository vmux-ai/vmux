use super::*;

impl<'w, 's> EditCoreReadOnlyItem<'w, 's> {
    pub(super) fn operator_span(
        &self,
        target: Target,
    ) -> Option<(Vec<std::ops::Range<usize>>, RegisterKind)> {
        if target == Target::Selection && self.mode.value == EditMode::VisualBlock {
            let rows = self.block_rows();
            if rows.iter().all(|r| r.is_empty()) {
                return None;
            }
            return Some((rows, RegisterKind::Blockwise));
        }
        let (range, kind) = self.operator_range(target)?;
        Some((vec![range], kind))
    }

    pub(super) fn operator_range(
        &self,
        target: Target,
    ) -> Option<(std::ops::Range<usize>, RegisterKind)> {
        match target {
            Target::Line(count) => Some((
                self.line_span(self.primary().head, count),
                RegisterKind::Linewise,
            )),
            Target::TextObject(obj) => {
                let r = obj.resolve(self.buffer, self.primary().head)?;
                if r.start >= r.end {
                    return None;
                }
                let kind = if obj.kind.is_linewise() {
                    RegisterKind::Linewise
                } else {
                    RegisterKind::Charwise
                };
                Some((r, kind))
            }
            Target::Selection => {
                let r = self.visual_range();
                if r.start >= r.end {
                    return None;
                }
                let kind = if self.mode.value == EditMode::VisualLine {
                    RegisterKind::Linewise
                } else {
                    RegisterKind::Charwise
                };
                Some((r, kind))
            }
            Target::Motion(m, count) => {
                let from = self.primary().head;
                let to = self.try_resolve_motion_n(from, m, count)?;
                let start = from.min(to);
                let mut end = from.max(to);
                match m.kind() {
                    MotionKind::Linewise => {
                        return Some((self.expand_linewise(start..end), RegisterKind::Linewise));
                    }
                    MotionKind::Inclusive => {
                        end = crate::host::edit::buffer::BufferOps(self.buffer)
                            .next_grapheme(end)
                            .min(crate::host::edit::buffer::TextBufferOps(self.buffer).len_chars());
                    }
                    MotionKind::Exclusive => {
                        let (end_line, end_col) =
                            crate::host::edit::buffer::TextBufferOps(self.buffer)
                                .char_to_coords(end);
                        if end_col == 0 && end > start && end_line > 0 {
                            let prev = end_line - 1;
                            let prev_end = crate::host::edit::buffer::TextBufferOps(self.buffer)
                                .line_to_char(prev)
                                + crate::host::edit::buffer::TextBufferOps(self.buffer)
                                    .line_len_chars(prev);
                            if prev_end >= start {
                                end = prev_end;
                                if start <= self.first_non_blank(start) {
                                    return Some((
                                        self.expand_linewise(start..end),
                                        RegisterKind::Linewise,
                                    ));
                                }
                            }
                        }
                    }
                }
                if start >= end {
                    return None;
                }
                Some((start..end, RegisterKind::Charwise))
            }
        }
    }

    pub(super) fn change_allows_empty_span(&self, target: Target) -> bool {
        match target {
            Target::Line(_) => true,
            Target::TextObject(obj) => obj.resolve(self.buffer, self.primary().head).is_some(),
            Target::Motion(m @ (Motion::LineEnd | Motion::Right), count) => self
                .try_resolve_motion_n(self.primary().head, m, count)
                .is_some(),
            _ => false,
        }
    }
}

impl EditCoreItem<'_, '_> {
    pub(crate) fn operate(
        &mut self,
        operator: Operator,
        target: Target,
        register: Option<char>,
    ) -> (bool, Option<RegisterValue>) {
        self.apply_operator(operator, target, register)
    }

    pub(super) fn apply_operator(
        &mut self,
        operator: Operator,
        target: Target,
        register: Option<char>,
    ) -> (bool, Option<RegisterValue>) {
        let Some((ranges, kind)) = self.operator_span(target) else {
            if operator == Operator::Change && self.view().change_allows_empty_span(target) {
                self.mode.value = EditMode::Insert;
            }
            return (false, None);
        };
        if kind == RegisterKind::Blockwise {
            let rows = ranges.clone();
            return self.apply_block_operator(operator, &rows, register);
        }
        let range = ranges[0].clone();
        let was_visual = self.mode.value.is_visual();
        match operator {
            Operator::Yank => {
                let text: String = self.buffer.rope.slice(range.clone()).chars().collect();
                let value = RegisterValue { text, kind };
                crate::edit::register::RegistersMut(&mut self.registers)
                    .write_yank(register, value.clone());
                if was_visual {
                    self.mode.value = EditMode::Normal;
                }
                self.set_caret(range.start);
                (false, Some(value))
            }
            Operator::Delete | Operator::Change => {
                let text: String = self.buffer.rope.slice(range.clone()).chars().collect();
                let had_newline = text.ends_with('\n');
                let value = RegisterValue { text, kind };
                crate::edit::register::RegistersMut(&mut self.registers)
                    .write_delete(register, value.clone());
                self.checkpoint(Group::Other);
                if operator == Operator::Change && kind == RegisterKind::Linewise {
                    let (line, _) = crate::host::edit::buffer::TextBufferOps(&self.buffer)
                        .char_to_coords(range.start);
                    let indent = self.line_indent(line);
                    self.buf_remove(range.clone());
                    self.mode.value = EditMode::Insert;
                    let tail = if had_newline { "\n" } else { "" };
                    self.buf_insert(range.start, &format!("{indent}{tail}"));
                    self.set_caret(range.start + indent.chars().count());
                } else {
                    self.buf_remove(range.clone());
                    if operator == Operator::Change {
                        self.mode.value = EditMode::Insert;
                    } else if was_visual {
                        self.mode.value = EditMode::Normal;
                    }
                    let at = range
                        .start
                        .min(crate::host::edit::buffer::TextBufferOps(&self.buffer).len_chars());
                    let caret = if kind == RegisterKind::Linewise {
                        self.first_non_blank(at)
                    } else {
                        at
                    };
                    self.set_caret(caret);
                }
                (true, Some(value))
            }
            Operator::Indent | Operator::Outdent => {
                if was_visual {
                    self.mode.value = EditMode::Normal;
                }
                self.apply_line_shift(operator, range)
            }
            Operator::Upper | Operator::Lower | Operator::ToggleCase => {
                let src: String = self.buffer.rope.slice(range.clone()).chars().collect();
                let out = Self::transform_case(&src, operator);
                if was_visual {
                    self.mode.value = EditMode::Normal;
                }
                if out == src {
                    self.set_caret(range.start);
                    return (false, None);
                }
                self.checkpoint(Group::Other);
                self.buf_remove(range.clone());
                self.buf_insert(range.start, &out);
                self.set_caret(range.start);
                (true, None)
            }
        }
    }
}
