use super::operator::{PendingTarget, RepeatedFind};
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
        let Some(reg) = key.chars().next().filter(|c| key.len() == c.len_utf8()) else {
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
        let times = input.parser.count.take().unwrap_or(1);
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
            out.extend(RepeatedFind::from((input, forward, till, key)).0);
            return Self;
        }
        if let Some(pending) = input.parser.mark_pending.take() {
            if let Some(name) = key.chars().next().filter(|c| key.len() == c.len_utf8()) {
                out.push(EditCommand::from((pending, name)));
            }
            return Self;
        }
        if let Some(record) = input.parser.macro_pending.take() {
            let _ = MacroKeyHandled::from((input, record, key, out));
            return Self;
        }
        if NormalCommands::try_from((&mut *input, key, &mut *out)).is_ok() {
            return Self;
        }
        if input.parser.g_pending {
            input.parser.g_pending = false;
            out.extend(PendingTarget::from((input, key)).0);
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
            out.extend(repeat_n(Redo, input.parser.count.take().unwrap_or(1)));
            return Self;
        }
        if let Ok(m) = Motion::try_from(key) {
            out.extend(repeat_n(Move(m), input.parser.count.take().unwrap_or(1)));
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
            input.parser.pending_op = Some(operator);
            input.parser.pending_op_key = Some(op_key);
            input.parser.op_count = input.parser.count.take();
            return Self;
        }
        let _ = NormalKeyCommands::from((input, key, out));
        Self
    }
}
