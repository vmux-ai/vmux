use super::*;

impl TryFrom<(&mut VimKeymap, &KeyInput)> for EditCommand {
    type Error = ();

    fn try_from((parser, k): (&mut VimKeymap, &KeyInput)) -> Result<Self, Self::Error> {
        if k.mods.ctrl && !k.mods.meta && !k.mods.alt {
            return Ok(match k.key.to_ascii_lowercase().as_str() {
                "w" => {
                    if parser.block_insert.is_some() {
                        let cut = parser
                            .block_text
                            .trim_end()
                            .char_indices()
                            .rev()
                            .find(|(_, c)| !c.is_alphanumeric() && *c != '_')
                            .map(|(i, c)| i + c.len_utf8())
                            .unwrap_or(0);
                        parser.block_text.truncate(cut);
                    }
                    DeleteWordBack
                }
                "h" => {
                    if parser.block_insert.is_some() {
                        parser.block_text.pop();
                    }
                    DeleteBack
                }
                "u" => {
                    parser.block_insert = None;
                    parser.block_text.clear();
                    EditCommand::Op {
                        operator: Operator::Delete,
                        target: Target::Motion(Motion::LineStart, 1),
                        register: parser.register.take(),
                    }
                }
                "t" => EditCommand::Op {
                    operator: Operator::Indent,
                    target: Target::Line(1),
                    register: parser.register.take(),
                },
                "d" => EditCommand::Op {
                    operator: Operator::Outdent,
                    target: Target::Line(1),
                    register: parser.register.take(),
                },
                " " => TriggerCompletion,
                _ => return Err(()),
            });
        }
        Ok(match k.key.as_str() {
            "Backspace" => {
                if parser.block_insert.is_some() {
                    parser.block_text.pop();
                }
                DeleteBack
            }
            "Tab" => {
                if parser.block_insert.is_some() {
                    parser.block_text.push('\t');
                }
                InsertTab
            }
            "Delete" | "Enter" | "Home" | "End" | "PageUp" | "PageDown" | "ArrowLeft"
            | "ArrowRight" | "ArrowUp" | "ArrowDown" => {
                parser.block_insert = None;
                parser.block_text.clear();
                match k.key.as_str() {
                    "Delete" => DeleteForward,
                    "Enter" => InsertNewline,
                    "Home" => Move(Motion::LineStart),
                    "End" => Move(Motion::LineEnd),
                    "PageUp" => Move(Motion::PageUp),
                    "PageDown" => Move(Motion::PageDown),
                    "ArrowLeft" => Move(Motion::Left),
                    "ArrowRight" => Move(Motion::Right),
                    "ArrowUp" => Move(Motion::Up),
                    _ => Move(Motion::Down),
                }
            }
            _ => return Err(()),
        })
    }
}

impl From<&EditCommand> for bool {
    fn from(cmd: &EditCommand) -> Self {
        match cmd {
            EditCommand::Op { operator, .. } => *operator != Operator::Yank,
            EditCommand::Put { .. }
            | EditCommand::ReplaceChar { .. }
            | EditCommand::JoinLines { .. }
            | EditCommand::OpenLine { .. }
            | EditCommand::InsertText(_)
            | EditCommand::InsertNewline
            | EditCommand::InsertTab
            | EditCommand::DeleteBack
            | EditCommand::DeleteForward
            | EditCommand::DeleteWordBack => true,
            _ => false,
        }
    }
}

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
                "r" => {
                    self.parser.register_pending = true;
                    vec![]
                }
                "o" => {
                    self.mode = EditMode::Normal;
                    self.parser.insert_after_next = true;
                    vec![SetMode(EditMode::Normal)]
                }
                _ => EditCommand::try_from((&mut *self.parser, k))
                    .map(|cmd| vec![cmd])
                    .unwrap_or_default(),
            };
        }
        if let Ok(cmd) = EditCommand::try_from((&mut *self.parser, k)) {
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
                text: mem::take(&mut self.parser.block_text),
            });
        }
        cmds.push(Move(Motion::LeftBounded));
        cmds.push(SetMode(EditMode::Normal));
        cmds
    }

    pub(crate) fn record_and_dispatch(&mut self, k: &KeyInput) -> Vec<EditCommand> {
        let p = &*self.parser;
        let at_command_start = p.pending_op.is_none()
            && p.pending_object.is_none()
            && p.pending_find.is_none()
            && p.macro_pending.is_none()
            && p.mark_pending.is_none()
            && !p.register_pending
            && !p.replace_pending
            && !p.g_pending
            && !p.z_pending;
        let stops_recording = p.macro_record.is_some()
            && k.key == "q"
            && !k.mods.ctrl
            && !k.mods.alt
            && !k.mods.meta
            && self.mode == EditMode::Normal
            && at_command_start;
        if let Some((_, body)) = self.parser.macro_record.as_mut()
            && !stops_recording
        {
            body.push(Recorded::from(k.clone()));
        }
        let repeating = k.key == "." && self.mode == EditMode::Normal && at_command_start;
        if !repeating {
            self.parser.pending_change.push(Recorded::from(k.clone()));
        }
        let cmds = self.dispatch(k);
        if repeating {
            self.parser.pending_change.clear();
            return cmds;
        }
        if cmds.iter().any(bool::from) {
            self.parser.in_change = true;
        }
        if self.parser.in_change {
            if self.mode == EditMode::Normal {
                self.parser.last_change = mem::take(&mut self.parser.pending_change);
                self.parser.in_change = false;
            }
        } else if self.mode == EditMode::Normal && self.is_idle() {
            self.parser.pending_change.clear();
        }
        cmds
    }
}
