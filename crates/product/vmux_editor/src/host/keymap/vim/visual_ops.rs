use super::visual::VisualPrefix;
use super::visual_keys::{SelectionKey, VisualOp};
use super::*;

pub(super) struct SelectionDispatch(pub(super) Vec<EditCommand>);

impl From<(&mut VimInput<'_>, &KeyInput)> for SelectionDispatch {
    fn from((input, k): (&mut VimInput<'_>, &KeyInput)) -> Self {
        if let Some(commands) = VisualPrefix::from((&mut *input, k.key.as_str())).0 {
            return Self(commands);
        }
        Self(SelectionKey::from((input, k.key.as_str())).0)
    }
}

pub(super) struct SelectionOperator(pub(super) Option<Vec<EditCommand>>);

impl From<(&mut VimInput<'_>, &str)> for SelectionOperator {
    fn from((input, key): (&mut VimInput<'_>, &str)) -> Self {
        Self(match key {
            "d" | "x" => Some(VisualOp::from((&mut *input, Operator::Delete)).0),
            "y" => Some(VisualOp::from((&mut *input, Operator::Yank)).0),
            "u" => Some(VisualOp::from((&mut *input, Operator::Lower)).0),
            "U" => Some(VisualOp::from((&mut *input, Operator::Upper)).0),
            "~" => Some(VisualOp::from((&mut *input, Operator::ToggleCase)).0),
            ">" => Some(VisualOp::from((&mut *input, Operator::Indent)).0),
            "<" => Some(VisualOp::from((&mut *input, Operator::Outdent)).0),
            "c" | "s" => Some({
                if input.mode == EditMode::VisualBlock {
                    input.parser.block_text.clear();
                    input.parser.block_insert = Some(false);
                }
                input.mode = EditMode::Insert;
                vec![EditCommand::from((
                    input,
                    Operator::Change,
                    Target::Selection,
                ))]
            }),
            "D" | "X" => Some({
                input.mode = EditMode::VisualLine;
                let cmd = EditCommand::from((&mut *input, Operator::Delete, Target::Selection));
                input.mode = EditMode::Normal;
                vec![
                    SetMode(EditMode::VisualLine),
                    cmd,
                    SetMode(EditMode::Normal),
                ]
            }),
            "C" | "S" | "R" => Some({
                input.mode = EditMode::Insert;
                let cmd = EditCommand::from((input, Operator::Change, Target::Selection));
                vec![SetMode(EditMode::VisualLine), cmd]
            }),
            "Y" => Some({
                input.mode = EditMode::Normal;
                let cmd = EditCommand::from((input, Operator::Yank, Target::Selection));
                vec![
                    SetMode(EditMode::VisualLine),
                    cmd,
                    SetMode(EditMode::Normal),
                ]
            }),
            "J" => Some({
                input.mode = EditMode::Normal;
                vec![
                    JoinLines {
                        count: 2,
                        spaces: true,
                    },
                    SetMode(EditMode::Normal),
                ]
            }),
            "p" | "P" => Some({
                input.mode = EditMode::Normal;
                vec![Put {
                    before: key == "P",
                    count: input.parser.count.take().unwrap_or(1),
                    register: input.parser.register.take(),
                }]
            }),
            "I" | "A" if input.mode == EditMode::VisualBlock => Some({
                input.parser.block_text.clear();
                input.parser.block_insert = Some(key == "A");
                input.mode = EditMode::Insert;
                vec![BeginBlockInsert { after: key == "A" }]
            }),
            _ => None,
        })
    }
}
