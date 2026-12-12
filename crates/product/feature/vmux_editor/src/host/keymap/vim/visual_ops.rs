use super::*;

impl VimInput<'_> {
    pub(super) fn visual(&mut self, k: &KeyInput) -> Vec<EditCommand> {
        if let Some(commands) = self.visual_prefix(k.key.as_str()) {
            return commands;
        }
        self.visual_key(k.key.as_str())
    }

    pub(super) fn visual_operator(&mut self, key: &str) -> Option<Vec<EditCommand>> {
        match key {
            "d" | "x" => Some(self.visual_op(Operator::Delete)),
            "y" => Some(self.visual_op(Operator::Yank)),
            "u" => Some(self.visual_op(Operator::Lower)),
            "U" => Some(self.visual_op(Operator::Upper)),
            "~" => Some(self.visual_op(Operator::ToggleCase)),
            ">" => Some(self.visual_op(Operator::Indent)),
            "<" => Some(self.visual_op(Operator::Outdent)),
            "c" | "s" => Some({
                if self.mode == EditMode::VisualBlock {
                    self.parser.block_text.clear();
                    self.parser.block_insert = Some(false);
                }
                self.enter_insert();
                vec![self.op(Operator::Change, Target::Selection)]
            }),
            "D" | "X" => Some({
                self.mode = EditMode::VisualLine;
                let cmd = self.op(Operator::Delete, Target::Selection);
                self.mode = EditMode::Normal;
                vec![
                    SetMode(EditMode::VisualLine),
                    cmd,
                    SetMode(EditMode::Normal),
                ]
            }),
            "C" | "S" | "R" => Some({
                self.enter_insert();
                let cmd = self.op(Operator::Change, Target::Selection);
                vec![SetMode(EditMode::VisualLine), cmd]
            }),
            "Y" => Some({
                self.mode = EditMode::Normal;
                let cmd = self.op(Operator::Yank, Target::Selection);
                vec![
                    SetMode(EditMode::VisualLine),
                    cmd,
                    SetMode(EditMode::Normal),
                ]
            }),
            "J" => Some({
                self.mode = EditMode::Normal;
                vec![
                    JoinLines {
                        count: 2,
                        spaces: true,
                    },
                    SetMode(EditMode::Normal),
                ]
            }),
            "p" | "P" => Some({
                self.mode = EditMode::Normal;
                vec![Put {
                    before: key == "P",
                    count: self.take_count(),
                    register: self.take_register(),
                }]
            }),
            "I" | "A" if self.mode == EditMode::VisualBlock => Some({
                self.parser.block_text.clear();
                self.parser.block_insert = Some(key == "A");
                self.mode = EditMode::Insert;
                vec![BeginBlockInsert { after: key == "A" }]
            }),
            _ => None,
        }
    }
}
