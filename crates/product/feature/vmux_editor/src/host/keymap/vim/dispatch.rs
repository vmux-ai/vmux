use super::*;
use crate::platform::{EditorPlatform, Host};

impl VimInput<'_> {
    pub(super) fn dispatch(&mut self, k: &KeyInput) -> Vec<EditCommand> {
        let armed = self.parser.insert_after_next;
        let mut cmds = self.dispatch_inner(k);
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

    pub(super) fn dispatch_inner(&mut self, k: &KeyInput) -> Vec<EditCommand> {
        if let Some(command) = k.lsp_action() {
            self.reset();
            return vec![command];
        }
        if let Some(commands) = Host::vim_desktop_shortcut(k) {
            self.reset();
            return commands;
        }
        if let Some(commands) = self.control_shortcut(k) {
            return commands;
        }

        if k.mods.ctrl
            && !k.mods.meta
            && !k.mods.alt
            && (k.key == "[" || k.key.eq_ignore_ascii_case("c"))
        {
            return match self.mode {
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
            };
        }
        match self.mode {
            EditMode::Insert | EditMode::Replace => self.insert(k),
            EditMode::Visual | EditMode::VisualLine | EditMode::VisualBlock => self.visual(k),
            EditMode::Normal | EditMode::CommandLine => self.normal(k),
        }
    }
}
