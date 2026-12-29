use super::*;
use crate::edit::register::Registers;

impl VimInput<'_> {
    pub(super) fn visual_prefix(&mut self, key: &str) -> Option<Vec<EditCommand>> {
        if let Some((forward, till)) = self.parser.pending_find.take() {
            return Some(self.resolve_find(forward, till, key));
        }

        if let Some(scope) = self.parser.pending_object.take() {
            let count = self.take_count();
            let Some(kind) = Self::text_object_kind(key) else {
                return Some(vec![]);
            };
            return Some(vec![SelectTextObject(TextObject {
                kind,
                around: scope == ObjectScope::Around,
                count,
            })]);
        }

        if self.parser.register_pending {
            self.parser.register_pending = false;
            if let Some(c) = Self::single_char(key) {
                self.parser.register = Some(c);
            }
            return Some(vec![]);
        }

        if self.parser.replace_pending {
            self.parser.replace_pending = false;
            if let Some(ch) = Self::single_char(key) {
                self.mode = EditMode::Normal;
                return Some(vec![
                    Op {
                        operator: Operator::Delete,
                        target: Target::Selection,
                        register: Some(Registers::BLACKHOLE),
                    },
                    InsertText(ch.to_string()),
                    SetMode(EditMode::Normal),
                ]);
            }
            return Some(vec![]);
        }

        if let Some(c) = Self::single_char(key)
            && c.is_ascii_digit()
            && !(c == '0' && self.parser.count.is_none())
        {
            let d = c as usize - '0' as usize;
            let next = self
                .parser
                .count
                .unwrap_or(0)
                .saturating_mul(10)
                .saturating_add(d)
                .min(Self::MAX_COUNT);
            self.parser.count = Some(next);
            return Some(vec![]);
        }

        if self.parser.g_pending {
            self.parser.g_pending = false;
            return Some(match key {
                "u" => self.visual_op(Operator::Lower),
                "U" => self.visual_op(Operator::Upper),
                "~" => self.visual_op(Operator::ToggleCase),
                "g" => {
                    if let Some(n) = self.parser.count.take() {
                        vec![Select(Motion::GotoLine(n.saturating_sub(1) as u32))]
                    } else {
                        vec![Select(Motion::DocStart)]
                    }
                }
                "e" => self.motion_command(Motion::WordEndPrev),
                "E" => self.motion_command(Motion::BigWordEndPrev),
                "_" => self.motion_command(Motion::LastNonBlank),
                _ => vec![],
            });
        }

        if let Some((forward, till)) = Self::find_prefix(key) {
            self.parser.pending_find = Some((forward, till));
            return Some(vec![]);
        }

        if key == ";" || key == "," {
            return Some(self.repeat_find(key == ","));
        }

        if let Some(m) = Self::motion_for(key) {
            let n = self.take_count();
            return Some(repeat_n(Select(m), n).collect());
        }

        None
    }
}
