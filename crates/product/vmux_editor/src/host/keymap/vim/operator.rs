use super::*;

pub(super) struct RepeatedFind(pub(super) Vec<EditCommand>);

impl From<(&mut VimInput<'_>, bool, bool, &str)> for RepeatedFind {
    fn from((input, forward, till, key): (&mut VimInput<'_>, bool, bool, &str)) -> Self {
        let Some(ch) = key.chars().next().filter(|c| key.len() == c.len_utf8()) else {
            let () = From::from(&mut *input.parser);
            return Self(vec![]);
        };
        input.parser.last_find = Some((ch, forward, till));
        Self(PendingTarget::from((input, Motion::FindChar { ch, forward, till })).0)
    }
}

impl From<(&mut VimInput<'_>, bool)> for RepeatedFind {
    fn from((input, reverse): (&mut VimInput<'_>, bool)) -> Self {
        let Some((ch, forward, till)) = input.parser.last_find else {
            return Self(vec![]);
        };
        let forward = if reverse { !forward } else { forward };
        Self(PendingTarget::from((input, Motion::FindChar { ch, forward, till })).0)
    }
}

pub(super) struct PendingTarget(pub(super) Vec<EditCommand>);

impl From<(&mut VimInput<'_>, Motion)> for PendingTarget {
    fn from((input, m): (&mut VimInput<'_>, Motion)) -> Self {
        if let Some(operator) = input.parser.pending_op.take() {
            let count = input
                .parser
                .op_count
                .take()
                .unwrap_or(1)
                .saturating_mul(input.parser.count.take().unwrap_or(1))
                .clamp(1, VimInput::MAX_COUNT);
            (input.parser.pending_op_key, input.parser.pending_object) = (None, None);
            if operator == Operator::Change {
                input.mode = EditMode::Insert;
            }
            return Self(vec![EditCommand::from((
                input,
                operator,
                Target::Motion(m, count),
            ))]);
        }
        let visual = matches!(
            input.mode,
            EditMode::Visual | EditMode::VisualLine | EditMode::VisualBlock
        );
        let n = input.parser.count.take().unwrap_or(1);
        Self(repeat_n(if visual { Select(m) } else { Move(m) }, n).collect())
    }
}

impl From<(&mut VimInput<'_>, Operator, &str)> for PendingTarget {
    fn from((input, operator, key): (&mut VimInput<'_>, Operator, &str)) -> Self {
        if let Some(scope) = input.parser.pending_object.take() {
            let count = input
                .parser
                .op_count
                .take()
                .unwrap_or(1)
                .saturating_mul(input.parser.count.take().unwrap_or(1))
                .clamp(1, VimInput::MAX_COUNT);
            input.parser.pending_op_key = None;
            let Ok(kind) = TextObjectKind::try_from(key) else {
                return Self(vec![]);
            };
            let target = Target::TextObject(TextObject {
                kind,
                around: scope == ObjectScope::Around,
                count,
            });
            if operator == Operator::Change {
                input.mode = EditMode::Insert;
            }
            return Self(vec![EditCommand::from((input, operator, target))]);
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

        let doubled = key
            .chars()
            .next()
            .filter(|c| key.len() == c.len_utf8())
            .zip(input.parser.pending_op_key)
            .is_some_and(|(a, b)| a == b);
        let has_count = input.parser.count.is_some() || input.parser.op_count.is_some();
        let count = input
            .parser
            .op_count
            .take()
            .unwrap_or(1)
            .saturating_mul(input.parser.count.take().unwrap_or(1))
            .clamp(1, VimInput::MAX_COUNT);
        input.parser.pending_op_key = None;

        let target = if doubled {
            Target::Line(count)
        } else if let Ok(m) = Motion::try_from(key) {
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
            input.mode = EditMode::Insert;
        }
        Self(vec![EditCommand::from((input, operator, target))])
    }
}
