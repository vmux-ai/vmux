use super::operator::{PendingTarget, RepeatedFind};
use super::visual_keys::VisualOp;
use super::*;
use crate::edit::register::Registers;

pub(super) struct VisualPrefix(pub(super) Option<Vec<EditCommand>>);

impl From<(&mut VimInput<'_>, &str)> for VisualPrefix {
    fn from((input, key): (&mut VimInput<'_>, &str)) -> Self {
        let single_char = key.chars().next().filter(|c| key.len() == c.len_utf8());
        if let Some((forward, till)) = input.parser.pending_find.take() {
            return Self(Some(RepeatedFind::from((input, forward, till, key)).0));
        }

        if let Some(scope) = input.parser.pending_object.take() {
            let count = input.parser.count.take().unwrap_or(1);
            let Ok(kind) = TextObjectKind::try_from(key) else {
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
            if let Some(c) = single_char {
                input.parser.register = Some(c);
            }
            return Self(Some(vec![]));
        }

        if input.parser.replace_pending {
            input.parser.replace_pending = false;
            if let Some(ch) = single_char {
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

        if let Some(c) = single_char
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
                "e" => PendingTarget::from((input, Motion::WordEndPrev)).0,
                "E" => PendingTarget::from((input, Motion::BigWordEndPrev)).0,
                "_" => PendingTarget::from((input, Motion::LastNonBlank)).0,
                _ => vec![],
            }));
        }

        let find = match key {
            "f" => Some((true, false)),
            "F" => Some((false, false)),
            "t" => Some((true, true)),
            "T" => Some((false, true)),
            _ => None,
        };
        if let Some((forward, till)) = find {
            input.parser.pending_find = Some((forward, till));
            return Self(Some(vec![]));
        }

        if key == ";" || key == "," {
            return Self(Some(RepeatedFind::from((&mut *input, key == ",")).0));
        }

        if let Ok(m) = Motion::try_from(key) {
            let n = input.parser.count.take().unwrap_or(1);
            return Self(Some(repeat_n(Select(m), n).collect()));
        }

        Self(None)
    }
}
