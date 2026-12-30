use super::insert::{InsertCommands, InsertExited};
use super::normal::NormalCommands;
use super::shortcuts::ControlChord;
use super::visual_ops::SelectionDispatch;
use super::*;
use crate::platform::VimDesktopShortcut;

#[derive(Clone, Copy)]
pub(crate) struct VimDispatched;

impl From<(&mut VimInput<'_>, &KeyInput, &mut Vec<EditCommand>)> for VimDispatched {
    fn from((input, k, out): (&mut VimInput<'_>, &KeyInput, &mut Vec<EditCommand>)) -> Self {
        let start = out.len();
        let armed = input.parser.insert_after_next;
        let shortcut = Option::<EditCommand>::from(k)
            .map(|c| vec![c])
            .or_else(|| VimDesktopShortcut::from(k).0);
        if let Some(commands) = shortcut {
            let () = From::from(&mut *input.parser);
            out.extend(commands);
        } else if let Some(commands) = ControlChord::from((&mut *input, k)).0 {
            out.extend(commands);
        } else {
            let ctrl_only = k.mods.ctrl && !k.mods.meta && !k.mods.alt;
            if ctrl_only && (k.key == "[" || k.key.eq_ignore_ascii_case("c")) {
                match input.mode {
                    EditMode::Insert | EditMode::Replace if k.key == "[" => {
                        let _ = InsertExited::from((&mut *input, &mut *out));
                    }
                    EditMode::Insert | EditMode::Replace => {
                        input.parser.block_insert = None;
                        input.parser.block_text.clear();
                        input.mode = EditMode::Normal;
                        out.extend([
                            EditCommand::Move(Motion::LeftBounded),
                            EditCommand::SetMode(EditMode::Normal),
                        ]);
                    }
                    EditMode::Visual | EditMode::VisualLine | EditMode::VisualBlock => {
                        let () = From::from(&mut *input.parser);
                        input.mode = EditMode::Normal;
                        out.push(EditCommand::SetMode(EditMode::Normal));
                    }
                    EditMode::Normal | EditMode::CommandLine => {
                        let () = From::from(&mut *input.parser);
                        out.push(EditCommand::CollapseCarets);
                    }
                }
            } else {
                match input.mode {
                    EditMode::Insert | EditMode::Replace => {
                        let _ = InsertCommands::from((&mut *input, k, &mut *out));
                    }
                    EditMode::Visual | EditMode::VisualLine | EditMode::VisualBlock => {
                        out.extend(SelectionDispatch::from((&mut *input, k)).0);
                    }
                    EditMode::Normal | EditMode::CommandLine => {
                        let _ = NormalCommands::from((&mut *input, k, &mut *out));
                    }
                }
            }
        }
        if armed && input.mode == EditMode::Normal && VimIdle::from(&*input).0 && out.len() > start
        {
            input.parser.insert_after_next = false;
            let opens_find = out[start..]
                .iter()
                .any(|cmd| matches!(cmd, EditCommand::OpenFind { .. }));
            if !opens_find {
                input.mode = EditMode::Insert;
                out.push(EditCommand::SetMode(EditMode::Insert));
            }
        }
        Self
    }
}
