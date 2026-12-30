use super::block_ops::BlockOperatorApplied;
use super::history::CheckpointRecorded;
use super::text_edit::TransformedCase;
use super::*;
use crate::edit::register::{RegisterDelete, RegisterYank};
use crate::edit::text_object::TextObjectSpan;

impl<'w, 's> EditCoreReadOnlyItem<'w, 's> {
    pub(super) fn operator_span(
        &self,
        target: Target,
    ) -> Option<(Vec<Range<usize>>, RegisterKind)> {
        if target == Target::Selection && self.mode.value == EditMode::VisualBlock {
            let rows = self.block_rows();
            if rows.iter().all(|r| r.is_empty()) {
                return None;
            }
            return Some((rows, RegisterKind::Blockwise));
        }
        let (range, kind) = match target {
            Target::Line(count) => {
                let BufferCoords(l0, _) = (self.buffer, self.primary().head).into();
                let total = LineCount::from(&self.buffer.rope).0;
                let last = l0
                    .saturating_add(count.max(1).saturating_sub(1))
                    .min(total.saturating_sub(1));
                let start = LineStart::from((self.buffer, l0)).0;
                let end = if last + 1 < total {
                    LineStart::from((self.buffer, last + 1)).0
                } else {
                    CharLen::from(&self.buffer.rope).0
                };
                (start..end, RegisterKind::Linewise)
            }
            Target::TextObject(obj) => {
                let r = TextObjectSpan::from((obj, self.buffer, self.primary().head)).0?;
                if r.start >= r.end {
                    return None;
                }
                let kind = if obj.kind == TextObjectKind::Paragraph {
                    RegisterKind::Linewise
                } else {
                    RegisterKind::Charwise
                };
                (r, kind)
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
                (r, kind)
            }
            Target::Motion(m, count) => {
                let from = self.primary().head;
                let to = super::motion::ResolvedMotion::from((self, from, m, count)).0?;
                let start = from.min(to);
                let mut end = from.max(to);
                match MotionKind::from(m) {
                    MotionKind::Linewise => {
                        return Some((
                            vec![self.expand_linewise(start..end)],
                            RegisterKind::Linewise,
                        ));
                    }
                    MotionKind::Inclusive => {
                        end = NextGrapheme::from((self.buffer, end))
                            .0
                            .min(CharLen::from(&self.buffer.rope).0);
                    }
                    MotionKind::Exclusive => {
                        let BufferCoords(end_line, end_col) = (self.buffer, end).into();
                        if end_col == 0 && end > start && end_line > 0 {
                            let prev = end_line - 1;
                            let prev_end = LineStart::from((self.buffer, prev)).0
                                + LineLength::from((self.buffer, prev)).0;
                            if prev_end >= start {
                                end = prev_end;
                                if start <= self.first_non_blank(start) {
                                    return Some((
                                        vec![self.expand_linewise(start..end)],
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
                (start..end, RegisterKind::Charwise)
            }
        };
        Some((vec![range], kind))
    }
}

impl From<(&mut EditCoreItem<'_, '_>, Operator, Target, Option<char>)> for EditOutcome {
    fn from(
        (core, operator, target, register): (
            &mut EditCoreItem<'_, '_>,
            Operator,
            Target,
            Option<char>,
        ),
    ) -> Self {
        let Some((ranges, kind)) = core.operator_span(target) else {
            let allows_empty = match target {
                Target::Line(_) | Target::Motion(Motion::LineEnd | Motion::Right, _) => true,
                Target::TextObject(obj) => {
                    TextObjectSpan::from((obj, &*core.buffer, core.primary().head))
                        .0
                        .is_some()
                }
                _ => false,
            };
            if operator == Operator::Change && allows_empty {
                core.mode.value = EditMode::Insert;
            }
            return Self::default();
        };
        if kind == RegisterKind::Blockwise {
            let rows = ranges.clone();
            let (text_changed, yank) =
                BlockOperatorApplied::from((core, operator, rows.as_slice(), register)).0;
            return Self {
                text_changed,
                yank,
                ..Self::default()
            };
        }
        let range = ranges[0].clone();
        let was_visual = core.mode.value.is_visual();
        let (text_changed, yank) = match operator {
            Operator::Yank => {
                let text = RopeSlice::from((&core.buffer.rope, range.clone())).to_string();
                let value = RegisterValue { text, kind };
                let _ = RegisterYank::from((&mut *core.registers, register, value.clone()));
                if was_visual {
                    core.mode.value = EditMode::Normal;
                }
                core.set_caret(range.start);
                (false, Some(value))
            }
            Operator::Delete | Operator::Change => {
                let text = RopeSlice::from((&core.buffer.rope, range.clone())).to_string();
                let had_newline = text.ends_with('\n');
                let value = RegisterValue { text, kind };
                let _ = RegisterDelete::from((&mut *core.registers, register, value.clone()));
                let _ = CheckpointRecorded::from((&mut *core, Group::Other));
                if operator == Operator::Change && kind == RegisterKind::Linewise {
                    let BufferCoords(line, _) = (&core.buffer, range.start).into();
                    let indent = core.line_indent(line);
                    core.buf_remove(range.clone());
                    core.mode.value = EditMode::Insert;
                    let tail = if had_newline { "\n" } else { "" };
                    core.buf_insert(range.start, &format!("{indent}{tail}"));
                    core.set_caret(range.start + indent.chars().count());
                } else {
                    core.buf_remove(range.clone());
                    if operator == Operator::Change {
                        core.mode.value = EditMode::Insert;
                    } else if was_visual {
                        core.mode.value = EditMode::Normal;
                    }
                    let at = range.start.min(CharLen::from(&core.buffer.rope).0);
                    let caret = if kind == RegisterKind::Linewise {
                        core.first_non_blank(at)
                    } else {
                        at
                    };
                    core.set_caret(caret);
                }
                (true, Some(value))
            }
            Operator::Indent | Operator::Outdent => {
                if was_visual {
                    core.mode.value = EditMode::Normal;
                }
                super::ranges::LineShift::from((core, operator, range)).0
            }
            Operator::Upper | Operator::Lower | Operator::ToggleCase => {
                let src = RopeSlice::from((&core.buffer.rope, range.clone())).to_string();
                let out = TransformedCase::from((src.as_str(), operator)).0;
                if was_visual {
                    core.mode.value = EditMode::Normal;
                }
                if out == src {
                    core.set_caret(range.start);
                    return Self::default();
                }
                let _ = CheckpointRecorded::from((&mut *core, Group::Other));
                core.buf_remove(range.clone());
                core.buf_insert(range.start, &out);
                core.set_caret(range.start);
                (true, None)
            }
        };
        Self {
            text_changed,
            yank,
            ..Self::default()
        }
    }
}
