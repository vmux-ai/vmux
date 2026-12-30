use super::*;

impl VimInput<'_> {
    pub(super) fn resolve_find(
        &mut self,
        forward: bool,
        till: bool,
        key: &str,
    ) -> Vec<EditCommand> {
        let Some(ch) = Self::single_char(key) else {
            self.reset();
            return vec![];
        };
        self.parser.last_find = Some((ch, forward, till));
        self.motion_command(Motion::FindChar { ch, forward, till })
    }
}

pub(super) struct RepeatedFind(pub(super) Vec<EditCommand>);

impl From<(&mut VimInput<'_>, bool)> for RepeatedFind {
    fn from((input, reverse): (&mut VimInput<'_>, bool)) -> Self {
        let Some((ch, forward, till)) = input.parser.last_find else {
            return Self(vec![]);
        };
        let forward = if reverse { !forward } else { forward };
        Self(input.motion_command(Motion::FindChar { ch, forward, till }))
    }
}

pub(super) struct PendingTarget(pub(super) Vec<EditCommand>);

impl From<(&mut VimInput<'_>, Operator, &str)> for PendingTarget {
    fn from((input, operator, key): (&mut VimInput<'_>, Operator, &str)) -> Self {
        if let Some(scope) = input.parser.pending_object.take() {
            let count = input.take_operator_count();
            input.parser.pending_op_key = None;
            let Some(kind) = VimInput::text_object_kind(key) else {
                return Self(vec![]);
            };
            let target = Target::TextObject(TextObject {
                kind,
                around: scope == ObjectScope::Around,
                count,
            });
            if operator == Operator::Change {
                input.enter_insert();
            }
            return Self(vec![input.op(operator, target)]);
        }

        if key == "i" || key == "a" {
            input.parser.pending_object = Some(if key == "i" {
                ObjectScope::Inner
            } else {
                ObjectScope::Around
            });
            input.parser.pending_op = Some(operator);
            return Self(vec![]);
        }

        if key == "g" {
            input.parser.pending_op = Some(operator);
            input.parser.g_pending = true;
            return Self(vec![]);
        }

        let doubled = VimInput::single_char(key)
            .zip(input.parser.pending_op_key)
            .is_some_and(|(a, b)| a == b);
        let has_count = input.parser.count.is_some() || input.parser.op_count.is_some();
        let count = input.take_operator_count();
        input.parser.pending_op_key = None;

        let target = if doubled {
            Target::Line(count)
        } else if let Some(m) = VimInput::motion_for(key) {
            Target::Motion(m, count)
        } else if key == "G" {
            if has_count {
                Target::Motion(Motion::GotoLine(count.saturating_sub(1) as u32), 1)
            } else {
                Target::Motion(Motion::DocEnd, 1)
            }
        } else {
            return Self(vec![]);
        };

        if operator == Operator::Change {
            input.enter_insert();
        }
        Self(vec![input.op(operator, target)])
    }
}
