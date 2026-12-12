use super::*;

impl VimInput<'_> {
    pub(super) fn visual_key(&mut self, key: &str) -> Vec<EditCommand> {
        if let Some(commands) = self.visual_operator(key) {
            return commands;
        }
        match key {
            "G" => {
                if let Some(n) = self.parser.count.take() {
                    vec![Select(Motion::GotoLine(n.saturating_sub(1) as u32))]
                } else {
                    vec![Select(Motion::DocEnd)]
                }
            }
            "g" => {
                self.parser.g_pending = true;
                vec![]
            }
            "|" => {
                let col = self.take_count();
                vec![Select(Motion::Column(col))]
            }
            "\"" => {
                self.parser.register_pending = true;
                vec![]
            }
            "r" => {
                self.parser.replace_pending = true;
                vec![]
            }
            "i" | "a" => {
                self.parser.pending_object = Some(if key == "i" {
                    ObjectScope::Inner
                } else {
                    ObjectScope::Around
                });
                vec![]
            }
            "o" => vec![SwapSelectionEnds],
            "v" => {
                self.mode = if self.mode == EditMode::Visual {
                    EditMode::Normal
                } else {
                    EditMode::Visual
                };
                vec![SetMode(self.mode)]
            }
            "V" => {
                self.mode = if self.mode == EditMode::VisualLine {
                    EditMode::Normal
                } else {
                    EditMode::VisualLine
                };
                vec![SetMode(self.mode)]
            }
            "Escape" => {
                self.reset();
                self.mode = EditMode::Normal;
                vec![SetMode(EditMode::Normal)]
            }
            _ => vec![],
        }
    }

    pub(super) fn visual_op(&mut self, operator: Operator) -> Vec<EditCommand> {
        self.mode = EditMode::Normal;
        let cmd = self.op(operator, Target::Selection);
        vec![cmd, EditCommand::SetMode(EditMode::Normal)]
    }
}
