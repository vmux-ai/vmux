use super::block_ops::BlockOperatorApplied;
use super::history::CheckpointRecorded;
use super::motion::ResolvedMotion;
use super::ranges::{BlockRows, LineIndent, LineShift, LinewiseRange};
use super::text_edit::TransformedCase;
use super::*;
use crate::edit::motion::FirstNonBlank;
use crate::edit::register::{RegisterDelete, RegisterYank};
use crate::edit::text_object::TextObjectSpan;

struct OperatorSpan(Option<(Vec<Range<usize>>, RegisterKind)>);

impl From<(&EditCoreReadOnlyItem<'_, '_>, Target)> for OperatorSpan {
    fn from((core, target): (&EditCoreReadOnlyItem<'_, '_>, Target)) -> Self {
        if target == Target::Selection && core.mode.value == EditMode::VisualBlock {
            let rows = BlockRows::from((core.buffer, core.carets)).0;
            if rows.iter().all(|r| r.is_empty()) {
                return Self(None);
            }
            return Self(Some((rows, RegisterKind::Blockwise)));
        }
        let primary = PrimarySelection::from(core.carets).0;
        let (range, kind) = match target {
            Target::Line(count) => {
                let BufferCoords(l0, _) = (core.buffer, primary.head).into();
                let total = LineCount::from(&core.buffer.rope).0;
                let last = l0
                    .saturating_add(count.max(1).saturating_sub(1))
                    .min(total.saturating_sub(1));
                let start = LineStart::from((core.buffer, l0)).0;
                let end = if last + 1 < total {
                    LineStart::from((core.buffer, last + 1)).0
                } else {
                    CharLen::from(&core.buffer.rope).0
                };
                (start..end, RegisterKind::Linewise)
            }
            Target::TextObject(obj) => {
                let Some(r) = TextObjectSpan::from((obj, core.buffer, primary.head)).0 else {
                    return Self(None);
                };
                if r.start >= r.end {
                    return Self(None);
                }
                let kind = if obj.kind == TextObjectKind::Paragraph {
                    RegisterKind::Linewise
                } else {
                    RegisterKind::Charwise
                };
                (r, kind)
            }
            Target::Selection => {
                let r = SelectionVisualRange::from((core, primary)).0;
                if r.start >= r.end {
                    return Self(None);
                }
                let kind = if core.mode.value == EditMode::VisualLine {
                    RegisterKind::Linewise
                } else {
                    RegisterKind::Charwise
                };
                (r, kind)
            }
            Target::Motion(m, count) => {
                let from = primary.head;
                let Some(to) = ResolvedMotion::from((core, from, m, count)).0 else {
                    return Self(None);
                };
                let start = from.min(to);
                let mut end = from.max(to);
                match MotionKind::from(m) {
                    MotionKind::Linewise => {
                        return Self(Some((
                            vec![LinewiseRange::from((core.buffer, start..end)).0],
                            RegisterKind::Linewise,
                        )));
                    }
                    MotionKind::Inclusive => {
                        end = NextGrapheme::from((core.buffer, end))
                            .0
                            .min(CharLen::from(&core.buffer.rope).0);
                    }
                    MotionKind::Exclusive => {
                        let BufferCoords(end_line, end_col) = (core.buffer, end).into();
                        if end_col == 0 && end > start && end_line > 0 {
                            let prev = end_line - 1;
                            let prev_end = LineStart::from((core.buffer, prev)).0
                                + LineLength::from((core.buffer, prev)).0;
                            if prev_end >= start {
                                end = prev_end;
                                if start <= FirstNonBlank::from((core.buffer, start)).0 {
                                    return Self(Some((
                                        vec![LinewiseRange::from((core.buffer, start..end)).0],
                                        RegisterKind::Linewise,
                                    )));
                                }
                            }
                        }
                    }
                }
                if start >= end {
                    return Self(None);
                }
                (start..end, RegisterKind::Charwise)
            }
        };
        Self(Some((vec![range], kind)))
    }
}

struct DeletedOperatorRange((bool, Option<RegisterValue>));

impl
    From<(
        &mut EditCoreItem<'_, '_>,
        Operator,
        Range<usize>,
        RegisterKind,
        Option<char>,
        bool,
    )> for DeletedOperatorRange
{
    fn from(
        (core, operator, range, kind, register, was_visual): (
            &mut EditCoreItem<'_, '_>,
            Operator,
            Range<usize>,
            RegisterKind,
            Option<char>,
            bool,
        ),
    ) -> Self {
        let text = RopeSlice::from((&core.buffer.rope, range.clone())).to_string();
        let had_newline = text.ends_with('\n');
        let value = RegisterValue { text, kind };
        let _ = RegisterDelete::from((&mut *core.registers, register, value.clone()));
        let _ = CheckpointRecorded::from((&mut *core, Group::Other));
        if operator == Operator::Change && kind == RegisterKind::Linewise {
            let BufferCoords(line, _) = (&core.buffer, range.start).into();
            let indent = LineIndent::from((&*core.buffer, line)).0;
            let _ = BufferRemoved::from((&mut *core, range.clone()));
            core.mode.value = EditMode::Insert;
            let tail = if had_newline { "\n" } else { "" };
            let _ =
                BufferInserted::from((&mut *core, range.start, format!("{indent}{tail}").as_str()));
            let _ = CaretSet::from((&mut *core, range.start + indent.chars().count()));
        } else {
            let _ = BufferRemoved::from((&mut *core, range.clone()));
            if operator == Operator::Change {
                core.mode.value = EditMode::Insert;
            } else if was_visual {
                core.mode.value = EditMode::Normal;
            }
            let at = range.start.min(CharLen::from(&core.buffer.rope).0);
            let caret = if kind == RegisterKind::Linewise {
                FirstNonBlank::from((&*core.buffer, at)).0
            } else {
                at
            };
            let _ = CaretSet::from((&mut *core, caret));
        }
        Self((true, Some(value)))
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
        let span = {
            let view = EditCoreReadOnlyItem::from(&*core);
            OperatorSpan::from((&view, target)).0
        };
        let Some((ranges, kind)) = span else {
            let head = PrimarySelection::from(&*core.carets).0.head;
            let allows_empty = match target {
                Target::Line(_) | Target::Motion(Motion::LineEnd | Motion::Right, _) => true,
                Target::TextObject(obj) => {
                    TextObjectSpan::from((obj, &*core.buffer, head)).0.is_some()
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
        let was_visual = matches!(
            core.mode.value,
            EditMode::Visual | EditMode::VisualLine | EditMode::VisualBlock
        );
        let (text_changed, yank) = match operator {
            Operator::Yank => {
                let text = RopeSlice::from((&core.buffer.rope, range.clone())).to_string();
                let value = RegisterValue { text, kind };
                let _ = RegisterYank::from((&mut *core.registers, register, value.clone()));
                if was_visual {
                    core.mode.value = EditMode::Normal;
                }
                let _ = CaretSet::from((&mut *core, range.start));
                (false, Some(value))
            }
            Operator::Delete | Operator::Change => {
                DeletedOperatorRange::from((core, operator, range, kind, register, was_visual)).0
            }
            Operator::Indent | Operator::Outdent => {
                if was_visual {
                    core.mode.value = EditMode::Normal;
                }
                LineShift::from((core, operator, range)).0
            }
            Operator::Upper | Operator::Lower | Operator::ToggleCase => {
                let src = RopeSlice::from((&core.buffer.rope, range.clone())).to_string();
                let out = TransformedCase::from((src.as_str(), operator)).0;
                if was_visual {
                    core.mode.value = EditMode::Normal;
                }
                if out == src {
                    let _ = CaretSet::from((&mut *core, range.start));
                    return Self::default();
                }
                let _ = CheckpointRecorded::from((&mut *core, Group::Other));
                let _ = BufferRemoved::from((&mut *core, range.clone()));
                let _ = BufferInserted::from((&mut *core, range.start, out.as_str()));
                let _ = CaretSet::from((&mut *core, range.start));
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
