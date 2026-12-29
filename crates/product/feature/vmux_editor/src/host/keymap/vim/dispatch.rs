use super::shortcuts::ControlChord;
use super::visual_ops::SelectionDispatch;
use super::*;
use crate::platform::VimDesktopShortcut;

impl VimInput<'_> {
    pub(crate) fn dispatch(&mut self, k: &KeyInput) -> Vec<EditCommand> {
        let armed = self.parser.insert_after_next;
        let shortcut = k
            .lsp_action()
            .map(|c| vec![c])
            .or_else(|| VimDesktopShortcut::from(k).0);
        let mut cmds = if let Some(commands) = shortcut {
            self.reset();
            commands
        } else if let Some(commands) = ControlChord::from((&mut *self, k)).0 {
            commands
        } else {
            let ctrl_only = k.mods.ctrl && !k.mods.meta && !k.mods.alt;
            if ctrl_only && (k.key == "[" || k.key.eq_ignore_ascii_case("c")) {
                match self.mode {
                    EditMode::Insert | EditMode::Replace if k.key == "[" => self.exit_insert(),
                    EditMode::Insert | EditMode::Replace => {
                        self.parser.block_insert = None;
                        self.parser.block_text.clear();
                        self.mode = EditMode::Normal;
                        vec![
                            EditCommand::Move(Motion::LeftBounded),
                            EditCommand::SetMode(EditMode::Normal),
                        ]
                    }
                    EditMode::Visual | EditMode::VisualLine | EditMode::VisualBlock => {
                        self.reset();
                        self.mode = EditMode::Normal;
                        vec![EditCommand::SetMode(EditMode::Normal)]
                    }
                    EditMode::Normal | EditMode::CommandLine => {
                        self.reset();
                        vec![EditCommand::CollapseCarets]
                    }
                }
            } else {
                match self.mode {
                    EditMode::Insert | EditMode::Replace => self.insert(k),
                    EditMode::Visual | EditMode::VisualLine | EditMode::VisualBlock => {
                        SelectionDispatch::from((&mut *self, k)).0
                    }
                    EditMode::Normal | EditMode::CommandLine => self.normal(k),
                }
            }
        };
        if armed && self.mode == EditMode::Normal && self.is_idle() && !cmds.is_empty() {
            self.parser.insert_after_next = false;
            let opens_find = cmds
                .iter()
                .any(|cmd| matches!(cmd, EditCommand::OpenFind { .. }));
            if !opens_find {
                self.mode = EditMode::Insert;
                cmds.push(EditCommand::SetMode(EditMode::Insert));
            }
        }
        cmds
    }
}
