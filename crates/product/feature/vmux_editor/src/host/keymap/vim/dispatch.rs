use super::*;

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

    #[cfg(target_os = "macos")]
    pub(super) fn desktop_shortcut(&mut self, k: &KeyInput) -> Option<Vec<EditCommand>> {
        if !k.mods.meta || k.mods.ctrl || k.mods.alt {
            return None;
        }

        let command = match k.key.to_ascii_lowercase().as_str() {
            "c" => Some(EditCommand::Op {
                operator: Operator::Yank,
                target: Target::Selection,
                register: None,
            }),
            "x" => Some(EditCommand::Op {
                operator: Operator::Delete,
                target: Target::Selection,
                register: None,
            }),
            "v" => Some(EditCommand::Paste),
            "a" => Some(EditCommand::Move(Motion::DocStart)),
            "s" => Some(EditCommand::Save),
            "z" if k.mods.shift => Some(EditCommand::Redo),
            "z" => Some(EditCommand::Undo),
            "y" => Some(EditCommand::Redo),
            _ => None,
        };
        if let Some(command) = command {
            self.reset();
            return Some(if k.key.eq_ignore_ascii_case("a") {
                vec![command, EditCommand::Select(Motion::DocEnd)]
            } else {
                vec![command]
            });
        }
        None
    }

    pub(super) fn dispatch_inner(&mut self, k: &KeyInput) -> Vec<EditCommand> {
        if let Some(command) = k.lsp_action() {
            self.reset();
            return vec![command];
        }
        #[cfg(target_os = "macos")]
        if let Some(commands) = self.desktop_shortcut(k) {
            return commands;
        }
        if let Some(commands) = self.control_shortcut(k) {
            return commands;
        }

        if k.mods.ctrl && !k.mods.meta && !k.mods.alt && k.key == "[" {
            return match self.mode {
                EditMode::Insert | EditMode::Replace => self.exit_insert(),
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

        if k.mods.ctrl && !k.mods.meta && !k.mods.alt && k.key.eq_ignore_ascii_case("c") {
            return match self.mode {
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
