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
            let block = BlockInsertText(&mut self.parser.block_insert, &mut self.parser.block_text);
            return match k.key.to_ascii_lowercase().as_str() {
                "w" => {
                    block.pop_word();
                    vec![DeleteWordBack]
                }
                "h" => {
                    block.pop_char();
                    vec![DeleteBack]
                }
                "u" => {
                    block.clear();
                    vec![self.op(Operator::Delete, Target::Motion(Motion::LineStart, 1))]
                }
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
                " " => vec![TriggerCompletion],
                _ => vec![],
            };
        }

        if let Some(cmd) =
            BlockInsertText(&mut self.parser.block_insert, &mut self.parser.block_text)
                .nav_or_edit(k.key.as_str())
        {
            return vec![cmd];
        }
        if k.key == "Escape" {
            return self.exit_insert();
        }
        vec![]
    }

    pub(super) fn exit_insert(&mut self) -> Vec<EditCommand> {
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

    pub(crate) fn record_and_dispatch(&mut self, k: &KeyInput) -> Vec<EditCommand> {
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

struct BlockInsertText<'a>(&'a mut Option<bool>, &'a mut String);

impl BlockInsertText<'_> {
    fn nav_or_edit(self, key: &str) -> Option<EditCommand> {
        Some(match key {
            "Backspace" => {
                self.pop_char();
                DeleteBack
            }
            "Delete" => {
                self.clear();
                DeleteForward
            }
            "Enter" => {
                self.clear();
                InsertNewline
            }
            "Tab" => {
                if self.0.is_some() {
                    self.1.push('\t');
                }
                InsertTab
            }
            "Home" => {
                self.clear();
                Move(Motion::LineStart)
            }
            "End" => {
                self.clear();
                Move(Motion::LineEnd)
            }
            "PageUp" => {
                self.clear();
                Move(Motion::PageUp)
            }
            "PageDown" => {
                self.clear();
                Move(Motion::PageDown)
            }
            "ArrowLeft" => {
                self.clear();
                Move(Motion::Left)
            }
            "ArrowRight" => {
                self.clear();
                Move(Motion::Right)
            }
            "ArrowUp" => {
                self.clear();
                Move(Motion::Up)
            }
            "ArrowDown" => {
                self.clear();
                Move(Motion::Down)
            }
            _ => return None,
        })
    }

    fn pop_char(self) {
        if self.0.is_some() {
            self.1.pop();
        }
    }

    fn pop_word(self) {
        if self.0.is_some() {
            let trimmed = self.1.trim_end();
            let cut = trimmed
                .char_indices()
                .rev()
                .find(|(_, c)| !c.is_alphanumeric() && *c != '_')
                .map(|(i, c)| i + c.len_utf8())
                .unwrap_or(0);
            self.1.truncate(cut);
        }
    }

    fn clear(self) {
        *self.0 = None;
        self.1.clear();
    }
}
