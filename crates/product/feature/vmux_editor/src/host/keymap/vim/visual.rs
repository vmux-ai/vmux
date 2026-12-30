use super::operator::RepeatedFind;
use super::visual_keys::VisualOp;
use super::*;
use crate::edit::register::Registers;

pub(super) struct VisualPrefix(pub(super) Option<Vec<EditCommand>>);

impl From<(&mut VimInput<'_>, &str)> for VisualPrefix {
    fn from((input, key): (&mut VimInput<'_>, &str)) -> Self {
        if let Some((forward, till)) = input.parser.pending_find.take() {
            return Self(Some(input.resolve_find(forward, till, key)));
        }

        if let Some(scope) = input.parser.pending_object.take() {
            let count = input.take_count();
            let Some(kind) = VimInput::text_object_kind(key) else {
                return Self(Some(vec![]));
            };
            return Self(Some(vec![SelectTextObject(TextObject {
                kind,
                around: scope == ObjectScope::Around,
                count,
            })]));
        }

        if input.parser.register_pending {
            input.parser.register_pending = false;
            if let Some(c) = VimInput::single_char(key) {
                input.parser.register = Some(c);
            }
            return Self(Some(vec![]));
        }

        if input.parser.replace_pending {
            input.parser.replace_pending = false;
            if let Some(ch) = VimInput::single_char(key) {
                input.mode = EditMode::Normal;
                return Self(Some(vec![
                    Op {
                        operator: Operator::Delete,
                        target: Target::Selection,
                        register: Some(Registers::BLACKHOLE),
                    },
                    InsertText(ch.to_string()),
                    SetMode(EditMode::Normal),
                ]));
            }
            return Self(Some(vec![]));
        }

        if let Some(c) = VimInput::single_char(key)
            && c.is_ascii_digit()
            && !(c == '0' && input.parser.count.is_none())
        {
            let d = c as usize - '0' as usize;
            let next = input
                .parser
                .count
                .unwrap_or(0)
                .saturating_mul(10)
                .saturating_add(d)
                .min(VimInput::MAX_COUNT);
            input.parser.count = Some(next);
            return Self(Some(vec![]));
        }

        if input.parser.g_pending {
            input.parser.g_pending = false;
            return Self(Some(match key {
                "u" => VisualOp::from((&mut *input, Operator::Lower)).0,
                "U" => VisualOp::from((&mut *input, Operator::Upper)).0,
                "~" => VisualOp::from((&mut *input, Operator::ToggleCase)).0,
                "g" => {
                    if let Some(n) = input.parser.count.take() {
                        vec![Select(Motion::GotoLine(n.saturating_sub(1) as u32))]
                    } else {
                        vec![Select(Motion::DocStart)]
                    }
                }
                "e" => input.motion_command(Motion::WordEndPrev),
                "E" => input.motion_command(Motion::BigWordEndPrev),
                "_" => input.motion_command(Motion::LastNonBlank),
                _ => vec![],
            }));
        }

        if let Some((forward, till)) = VimInput::find_prefix(key) {
            input.parser.pending_find = Some((forward, till));
            return Self(Some(vec![]));
        }

        if key == ";" || key == "," {
            return Self(Some(RepeatedFind::from((&mut *input, key == ",")).0));
        }

        if let Some(m) = VimInput::motion_for(key) {
            let n = input.take_count();
            return Self(Some(repeat_n(Select(m), n).collect()));
        }

        Self(None)
    }
}
