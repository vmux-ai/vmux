use super::*;

impl VimInput<'_> {
    pub(super) fn normal(&mut self, k: &KeyInput) -> Vec<EditCommand> {
        let key = k.key.as_str();
        if let Some(commands) = self.normal_literal(key) {
            return commands;
        }
        if let Some(commands) = self.normal_prefix(key) {
            return commands;
        }
        if self.parser.g_pending {
            self.parser.g_pending = false;
            return self.normal_g(key);
        }

        if self.parser.z_pending {
            self.parser.z_pending = false;
            return match key {
                "a" => vec![FoldToggle],
                "o" => vec![FoldOpen],
                "c" => vec![FoldClose],
                "A" => vec![FoldToggleRecursive],
                "R" => vec![UnfoldAll],
                "M" => vec![FoldAll],
                "z" => vec![ScrollCursorTo(ScrollPlacement::Center)],
                "t" => vec![ScrollCursorTo(ScrollPlacement::Top)],
                "b" => vec![ScrollCursorTo(ScrollPlacement::Bottom)],
                _ => vec![],
            };
        }

        if key == "r" && k.mods.ctrl {
            let n = self.take_count();
            return std::iter::repeat_n(Redo, n).collect();
        }

        if let Some(m) = Self::motion_for(key) {
            let n = self.take_count();
            return std::iter::repeat_n(Move(m), n).collect();
        }

        if let Some((operator, op_key)) = Self::operator_for(key) {
            self.start_operator(operator, op_key);
            return vec![];
        }

        self.normal_key(key)
    }

    pub(super) fn normal_literal(&mut self, key: &str) -> Option<Vec<EditCommand>> {
        if let Some((forward, till)) = self.parser.pending_find.take() {
            return Some(self.resolve_find(forward, till, key));
        }

        if let Some(pending) = self.parser.mark_pending.take() {
            let Some(name) = Self::single_char(key) else {
                return Some(vec![]);
            };
            return Some(match pending {
                PendingMark::Set => vec![SetMark(name)],
                PendingMark::GotoExact => vec![GotoMark {
                    name,
                    linewise: false,
                }],
                PendingMark::GotoLine => vec![GotoMark {
                    name,
                    linewise: true,
                }],
            });
        }

        if let Some(record) = self.parser.macro_pending.take() {
            let Some(reg) = Self::single_char(key) else {
                return Some(vec![]);
            };
            if record {
                self.parser.macro_record = Some((reg, Vec::new()));
                return Some(vec![]);
            }
            let reg = if reg == '@' {
                match self.parser.last_macro {
                    Some(r) => r,
                    None => return Some(vec![]),
                }
            } else {
                reg
            };
            self.parser.last_macro = Some(reg);
            let Some(body) = self.parser.macros.get(&reg).cloned() else {
                return Some(vec![]);
            };
            let times = self.take_count();
            return Some(self.replay(&body, times));
        }

        None
    }
}
