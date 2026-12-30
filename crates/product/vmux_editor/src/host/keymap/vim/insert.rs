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

#[derive(Clone, Copy)]
pub(super) struct InsertCommands;

impl From<(&mut VimInput<'_>, &KeyInput, &mut Vec<EditCommand>)> for InsertCommands {
    fn from((input, k, out): (&mut VimInput<'_>, &KeyInput, &mut Vec<EditCommand>)) -> Self {
        if input.parser.register_pending {
            input.parser.register_pending = false;
            if let Some(reg) = k.key.chars().next().filter(|c| k.key.len() == c.len_utf8()) {
                out.push(Put {
                    before: true,
                    count: 1,
                    register: Some(reg),
                });
            }
            return Self;
        }
        if k.mods.ctrl && !k.mods.meta && !k.mods.alt {
            match k.key.to_ascii_lowercase().as_str() {
                "r" => input.parser.register_pending = true,
                "o" => {
                    input.mode = EditMode::Normal;
                    input.parser.insert_after_next = true;
                    out.push(SetMode(EditMode::Normal));
                }
                _ => {
                    if let Ok(cmd) = EditCommand::try_from((&mut *input.parser, k)) {
                        out.push(cmd);
                    }
                }
            }
            return Self;
        }
        if let Ok(cmd) = EditCommand::try_from((&mut *input.parser, k)) {
            out.push(cmd);
            return Self;
        }
        if k.key == "Escape" {
            let _ = InsertExited::from((input, out));
        }
        Self
    }
}

#[derive(Clone, Copy)]
pub(super) struct InsertExited;

impl From<(&mut VimInput<'_>, &mut Vec<EditCommand>)> for InsertExited {
    fn from((input, out): (&mut VimInput<'_>, &mut Vec<EditCommand>)) -> Self {
        input.mode = EditMode::Normal;
        if input.parser.block_insert.take().is_some() {
            out.push(FinishBlockInsert {
                text: mem::take(&mut input.parser.block_text),
            });
        }
        out.push(Move(Motion::LeftBounded));
        out.push(SetMode(EditMode::Normal));
        Self
    }
}

#[derive(Clone, Copy)]
pub(crate) struct RecordedDispatch;

impl From<(&mut VimInput<'_>, &KeyInput, &mut Vec<EditCommand>)> for RecordedDispatch {
    fn from((input, k, out): (&mut VimInput<'_>, &KeyInput, &mut Vec<EditCommand>)) -> Self {
        let p = &*input.parser;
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
            && input.mode == EditMode::Normal
            && at_command_start;
        if let Some((_, body)) = input.parser.macro_record.as_mut()
            && !stops_recording
        {
            body.push(Recorded::from(k.clone()));
        }
        let repeating = k.key == "." && input.mode == EditMode::Normal && at_command_start;
        if !repeating {
            input.parser.pending_change.push(Recorded::from(k.clone()));
        }
        let start = out.len();
        let _ = VimDispatched::from((&mut *input, k, &mut *out));
        if repeating {
            input.parser.pending_change.clear();
            return Self;
        }
        if out[start..].iter().any(bool::from) {
            input.parser.in_change = true;
        }
        if input.parser.in_change {
            if input.mode == EditMode::Normal {
                input.parser.last_change = mem::take(&mut input.parser.pending_change);
                input.parser.in_change = false;
            }
        } else if input.mode == EditMode::Normal && VimIdle::from(&*input).0 {
            input.parser.pending_change.clear();
        }
        Self
    }
}
