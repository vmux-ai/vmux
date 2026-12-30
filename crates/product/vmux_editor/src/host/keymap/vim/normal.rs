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

#[derive(Clone, Copy)]
struct MacroKeyHandled;

impl From<(&mut VimInput<'_>, bool, &str, &mut Vec<EditCommand>)> for MacroKeyHandled {
    fn from(
        (input, record, key, out): (&mut VimInput<'_>, bool, &str, &mut Vec<EditCommand>),
    ) -> Self {
        let Some(reg) = VimInput::single_char(key) else {
            return Self;
        };
        if record {
            input.parser.macro_record = Some((reg, Vec::new()));
            return Self;
        }
        let Some(reg) = (if reg == '@' {
            input.parser.last_macro
        } else {
            Some(reg)
        }) else {
            return Self;
        };
        input.parser.last_macro = Some(reg);
        let Some(body) = input.parser.macros.get(&reg).cloned() else {
            return Self;
        };
        let times = input.take_count();
        if input.parser.replaying {
            return Self;
        }
        input.parser.replaying = true;
        for _ in 0..times.max(1) {
            for recorded in &body {
                if let Some(k) = &recorded.key {
                    let _ = VimDispatched::from((&mut *input, k, &mut *out));
                } else if let Some(t) = &recorded.text {
                    if input.parser.block_insert.is_some() {
                        input.parser.block_text.push_str(t);
                    }
                    if input.mode == EditMode::Replace {
                        out.push(OvertypeText(t.clone()));
                    } else {
                        out.push(InsertText(t.clone()));
                    }
                }
            }
        }
        input.parser.replaying = false;
        Self
    }
}

#[derive(Clone, Copy)]
pub(super) struct NormalCommands;

impl From<(&mut VimInput<'_>, &KeyInput, &mut Vec<EditCommand>)> for NormalCommands {
    fn from((input, k, out): (&mut VimInput<'_>, &KeyInput, &mut Vec<EditCommand>)) -> Self {
        let key = k.key.as_str();
        if let Some((forward, till)) = input.parser.pending_find.take() {
            out.extend(input.resolve_find(forward, till, key));
            return Self;
        }
        if let Some(pending) = input.parser.mark_pending.take() {
            if let Some(name) = VimInput::single_char(key) {
                out.push(EditCommand::from((pending, name)));
            }
            return Self;
        }
        if let Some(record) = input.parser.macro_pending.take() {
            let _ = MacroKeyHandled::from((input, record, key, out));
            return Self;
        }
        if let Some(commands) = input.normal_prefix(key) {
            out.extend(commands);
            return Self;
        }
        if input.parser.g_pending {
            input.parser.g_pending = false;
            out.extend(input.normal_g(key));
            return Self;
        }
        if input.parser.z_pending {
            input.parser.z_pending = false;
            match key {
                "a" => out.push(FoldToggle),
                "o" => out.push(FoldOpen),
                "c" => out.push(FoldClose),
                "A" => out.push(FoldToggleRecursive),
                "R" => out.push(UnfoldAll),
                "M" => out.push(FoldAll),
                "z" => out.push(ScrollCursorTo(ScrollPlacement::Center)),
                "t" => out.push(ScrollCursorTo(ScrollPlacement::Top)),
                "b" => out.push(ScrollCursorTo(ScrollPlacement::Bottom)),
                _ => {}
            }
            return Self;
        }
        if key == "r" && k.mods.ctrl {
            out.extend(repeat_n(Redo, input.take_count()));
            return Self;
        }
        if let Some(m) = VimInput::motion_for(key) {
            out.extend(repeat_n(Move(m), input.take_count()));
            return Self;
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
            input.start_operator(operator, op_key);
            return Self;
        }
        let _ = NormalKeyCommands::from((input, key, out));
        Self
    }
}
