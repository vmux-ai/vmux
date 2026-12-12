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

    pub(super) fn repeat_find(&mut self, reverse: bool) -> Vec<EditCommand> {
        let Some((ch, forward, till)) = self.parser.last_find else {
            return vec![];
        };
        let forward = if reverse { !forward } else { forward };
        self.motion_command(Motion::FindChar { ch, forward, till })
    }

    pub(super) fn operator_pending(&mut self, operator: Operator, key: &str) -> Vec<EditCommand> {
        if let Some(scope) = self.parser.pending_object.take() {
            let count = self.take_operator_count();
            self.parser.pending_op_key = None;
            let Some(kind) = Self::text_object_kind(key) else {
                return vec![];
            };
            let target = Target::TextObject(TextObject {
                kind,
                around: scope == ObjectScope::Around,
                count,
            });
            if operator == Operator::Change {
                self.enter_insert();
            }
            return vec![self.op(operator, target)];
        }

        if key == "i" || key == "a" {
            self.parser.pending_object = Some(if key == "i" {
                ObjectScope::Inner
            } else {
                ObjectScope::Around
            });
            self.parser.pending_op = Some(operator);
            return vec![];
        }

        if key == "g" {
            self.parser.pending_op = Some(operator);
            self.parser.g_pending = true;
            return vec![];
        }

        let doubled = Self::single_char(key)
            .zip(self.parser.pending_op_key)
            .is_some_and(|(a, b)| a == b);
        let has_count = self.parser.count.is_some() || self.parser.op_count.is_some();
        let count = self.take_operator_count();
        self.parser.pending_op_key = None;

        let target = if doubled {
            Target::Line(count)
        } else if let Some(m) = Self::motion_for(key) {
            Target::Motion(m, count)
        } else if key == "G" {
            if has_count {
                Target::Motion(Motion::GotoLine(count.saturating_sub(1) as u32), 1)
            } else {
                Target::Motion(Motion::DocEnd, 1)
            }
        } else {
            return vec![];
        };

        if operator == Operator::Change {
            self.enter_insert();
        }
        vec![self.op(operator, target)]
    }
}
