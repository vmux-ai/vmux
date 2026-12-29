use super::*;

impl From<(PendingMark, char)> for EditCommand {
    fn from((pending, name): (PendingMark, char)) -> Self {
        match pending {
            PendingMark::Set => SetMark(name),
            PendingMark::GotoExact => GotoMark {
                name,
                linewise: false,
            },
            PendingMark::GotoLine => GotoMark {
                name,
                linewise: true,
            },
        }
    }
}

impl VimInput<'_> {
    pub(super) fn normal(&mut self, k: &KeyInput) -> Vec<EditCommand> {
        let key = k.key.as_str();
        if let Some((forward, till)) = self.parser.pending_find.take() {
            return self.resolve_find(forward, till, key);
        }
        if let Some(pending) = self.parser.mark_pending.take() {
            return Self::single_char(key)
                .map(|name| vec![EditCommand::from((pending, name))])
                .unwrap_or_default();
        }
        if let Some(record) = self.parser.macro_pending.take() {
            let Some(reg) = Self::single_char(key) else {
                return vec![];
            };
            if record {
                self.parser.macro_record = Some((reg, Vec::new()));
                return vec![];
            }
            let Some(reg) = (if reg == '@' {
                self.parser.last_macro
            } else {
                Some(reg)
            }) else {
                return vec![];
            };
            self.parser.last_macro = Some(reg);
            let Some(body) = self.parser.macros.get(&reg).cloned() else {
                return vec![];
            };
            let times = self.take_count();
            if self.parser.replaying {
                return vec![];
            }
            self.parser.replaying = true;
            let mut out = Vec::new();
            for _ in 0..times.max(1) {
                for input in &body {
                    if let Some(k) = &input.key {
                        out.extend(self.dispatch(k));
                    } else if let Some(t) = &input.text {
                        if self.parser.block_insert.is_some() {
                            self.parser.block_text.push_str(t);
                        }
                        if self.mode == EditMode::Replace {
                            out.push(OvertypeText(t.clone()));
                        } else {
                            out.push(InsertText(t.clone()));
                        }
                    }
                }
            }
            self.parser.replaying = false;
            return out;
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
            return repeat_n(Redo, self.take_count()).collect();
        }
        if let Some(m) = Self::motion_for(key) {
            return repeat_n(Move(m), self.take_count()).collect();
        }
        if let Some((operator, op_key)) = match key {
            "d" => Some((Operator::Delete, 'd')),
            "c" => Some((Operator::Change, 'c')),
            "y" => Some((Operator::Yank, 'y')),
            ">" => Some((Operator::Indent, '>')),
            "<" => Some((Operator::Outdent, '<')),
            "=" => Some((Operator::Indent, '=')),
            _ => None,
        } {
            self.start_operator(operator, op_key);
            return vec![];
        }
        self.normal_key(key)
    }
}
