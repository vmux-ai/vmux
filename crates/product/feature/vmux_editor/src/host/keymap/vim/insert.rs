use super::*;

impl VimInput<'_> {
    pub(super) fn insert(&mut self, k: &KeyInput) -> Vec<EditCommand> {
        if self.parser.register_pending {
            self.parser.register_pending = false;
            let Some(reg) = Self::single_char(&k.key) else {
                return vec![];
            };
            return vec![Put {
                before: true,
                count: 1,
                register: Some(reg),
            }];
        }

        if k.mods.ctrl && !k.mods.meta && !k.mods.alt {
            return match k.key.to_ascii_lowercase().as_str() {
                "w" => vec![DeleteWordBack],
                "h" => vec![DeleteBack],
                "u" => vec![self.op(Operator::Delete, Target::Motion(Motion::LineStart, 1))],
                "t" => vec![self.op(Operator::Indent, Target::Line(1))],
                "d" => vec![self.op(Operator::Outdent, Target::Line(1))],
                "r" => {
                    self.parser.register_pending = true;
                    vec![]
                }
                "o" => {
                    self.mode = EditMode::Normal;
                    self.parser.insert_after_next = true;
                    vec![SetMode(EditMode::Normal)]
                }
                _ => vec![],
            };
        }

        match k.key.as_str() {
            "Escape" => {
                self.mode = EditMode::Normal;
                let mut cmds = Vec::new();
                if self.parser.block_insert.take().is_some() {
                    cmds.push(FinishBlockInsert {
                        text: std::mem::take(&mut self.parser.block_text),
                    });
                }
                cmds.push(Move(Motion::LeftBounded));
                cmds.push(SetMode(EditMode::Normal));
                cmds
            }
            "Backspace" => vec![DeleteBack],
            "Delete" => vec![DeleteForward],
            "Enter" => vec![InsertNewline],
            "Tab" => vec![InsertTab],
            "ArrowLeft" => vec![Move(Motion::Left)],
            "ArrowRight" => vec![Move(Motion::Right)],
            "ArrowUp" => vec![Move(Motion::Up)],
            "ArrowDown" => vec![Move(Motion::Down)],
            _ => vec![],
        }
    }

    pub(super) fn record_and_dispatch(&mut self, k: &KeyInput) -> Vec<EditCommand> {
        let stops_recording = self.parser.macro_record.is_some()
            && k.key == "q"
            && !k.mods.ctrl
            && !k.mods.alt
            && !k.mods.meta
            && self.mode == EditMode::Normal
            && self.is_command_start();
        if let Some((_, body)) = self.parser.macro_record.as_mut()
            && !stops_recording
        {
            body.push(Recorded::key(k.clone()));
        }

        let repeating = k.key == "." && self.mode == EditMode::Normal && self.is_command_start();
        if !repeating {
            self.parser.pending_change.push(Recorded::key(k.clone()));
        }

        let cmds = self.dispatch(k);

        if repeating {
            self.parser.pending_change.clear();
            return cmds;
        }
        if cmds.iter().any(Self::is_change) {
            self.parser.in_change = true;
        }
        if self.parser.in_change {
            if self.mode == EditMode::Normal {
                self.parser.last_change = std::mem::take(&mut self.parser.pending_change);
                self.parser.in_change = false;
            }
        } else if self.mode == EditMode::Normal && self.is_idle() {
            self.parser.pending_change.clear();
        }
        cmds
    }
}
