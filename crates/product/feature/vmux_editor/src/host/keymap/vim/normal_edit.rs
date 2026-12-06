use super::*;

impl VimInput<'_> {
    pub(super) fn normal_edit_key(&mut self, key: &str) -> Option<Vec<EditCommand>> {
        match key {
            "i" => Some({
                self.enter_insert();
                vec![SetMode(EditMode::Insert)]
            }),
            "a" => Some({
                self.enter_insert();
                vec![SetMode(EditMode::Insert), Move(Motion::Right)]
            }),
            "I" => Some({
                self.enter_insert();
                vec![SetMode(EditMode::Insert), Move(Motion::FirstNonBlank)]
            }),
            "A" => Some({
                self.enter_insert();
                vec![SetMode(EditMode::Insert), Move(Motion::LineEnd)]
            }),
            "o" => Some({
                self.enter_insert();
                vec![OpenLine { above: false }]
            }),
            "O" => Some({
                self.enter_insert();
                vec![OpenLine { above: true }]
            }),
            "x" => Some({
                let count = self.take_count();
                vec![self.op(Operator::Delete, Target::Motion(Motion::Right, count))]
            }),
            "X" => Some({
                let count = self.take_count();
                vec![self.op(Operator::Delete, Target::Motion(Motion::Left, count))]
            }),
            "D" => Some({
                let _ = self.take_count();
                vec![self.op(Operator::Delete, Target::Motion(Motion::LineEnd, 1))]
            }),
            "C" => Some({
                let _ = self.take_count();
                self.enter_insert();
                vec![self.op(Operator::Change, Target::Motion(Motion::LineEnd, 1))]
            }),
            "s" => Some({
                let count = self.take_count();
                self.enter_insert();
                vec![self.op(Operator::Change, Target::Motion(Motion::Right, count))]
            }),
            "S" => Some({
                let count = self.take_count();
                self.enter_insert();
                vec![self.op(Operator::Change, Target::Line(count))]
            }),
            "Y" => Some({
                let count = self.take_count();
                vec![self.op(Operator::Yank, Target::Line(count))]
            }),
            "J" => Some(vec![JoinLines {
                count: self.take_count(),
                spaces: true,
            }]),
            "~" => Some({
                let count = self.take_count();
                let mut cmds =
                    vec![self.op(Operator::ToggleCase, Target::Motion(Motion::Right, count))];
                cmds.extend(std::iter::repeat_n(Move(Motion::RightBounded), count));
                cmds
            }),
            "p" | "P" => Some({
                let count = self.take_count();
                vec![Put {
                    before: key == "P",
                    count,
                    register: self.take_register(),
                }]
            }),
            _ => None,
        }
    }
}
