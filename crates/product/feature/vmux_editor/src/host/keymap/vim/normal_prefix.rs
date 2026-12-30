use super::operator::{PendingTarget, RepeatedFind};
use super::*;

impl VimInput<'_> {
    pub(super) fn normal_prefix(&mut self, key: &str) -> Option<Vec<EditCommand>> {
        if self.parser.register_pending {
            self.parser.register_pending = false;
            if let Some(c) = Self::single_char(key) {
                self.parser.register = Some(c);
            }
            return Some(vec![]);
        }

        if self.parser.replace_pending {
            self.parser.replace_pending = false;
            let count = self.take_count();
            if let Some(ch) = Self::single_char(key) {
                return Some(vec![ReplaceChar { ch, count }]);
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

        if !self.awaits_literal_key() {
            if let Some((forward, till)) = Self::find_prefix(key) {
                self.parser.pending_find = Some((forward, till));
                return Some(vec![]);
            }
            if key == ";" || key == "," {
                return Some(RepeatedFind::from((&mut *self, key == ",")).0);
            }
        }

        if !self.parser.g_pending
            && let Some(operator) = self.parser.pending_op.take()
        {
            return Some(PendingTarget::from((&mut *self, operator, key)).0);
        }

        None
    }

    pub(super) fn normal_g(&mut self, key: &str) -> Vec<EditCommand> {
        if self.parser.pending_op.is_none()
            && let Some((operator, op_key)) = Self::g_operator(key)
        {
            self.start_operator(operator, op_key);
            return vec![];
        }
        match key {
            "g" => {
                let motion = if self.parser.count.is_some() || self.parser.op_count.is_some() {
                    let n = if self.parser.pending_op.is_some() {
                        self.take_operator_count()
                    } else {
                        self.take_count()
                    };
                    Motion::GotoLine(n.saturating_sub(1) as u32)
                } else {
                    Motion::DocStart
                };
                self.motion_command(motion)
            }
            "d" => vec![GotoDefinition],
            "r" => vec![FindReferences],
            "R" => vec![BeginRename],
            "e" => self.motion_command(Motion::WordEndPrev),
            "E" => self.motion_command(Motion::BigWordEndPrev),
            "_" => self.motion_command(Motion::LastNonBlank),
            "0" => self.motion_command(Motion::LineStart),
            "$" => self.motion_command(Motion::LineEnd),
            "j" => self.motion_command(Motion::Down),
            "k" => self.motion_command(Motion::Up),
            "-" | "+" => vec![UndoTime {
                forward: key == "+",
                count: self.take_count(),
            }],
            ";" | "," => vec![ChangeList {
                back: key == ";",
                count: self.take_count(),
            }],
            "J" => vec![JoinLines {
                count: self.take_count(),
                spaces: false,
            }],
            _ => {
                (
                    self.parser.pending_op,
                    self.parser.pending_op_key,
                    self.parser.op_count,
                ) = (None, None, None);
                vec![]
            }
        }
    }
}
