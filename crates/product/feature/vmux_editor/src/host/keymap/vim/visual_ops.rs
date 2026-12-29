use super::visual_keys::SelectionKey;
use super::*;

pub(super) struct SelectionDispatch(pub(super) Vec<EditCommand>);

impl From<(&mut VimInput<'_>, &KeyInput)> for SelectionDispatch {
    fn from((input, k): (&mut VimInput<'_>, &KeyInput)) -> Self {
        if let Some(commands) = input.visual_prefix(k.key.as_str()) {
            return Self(commands);
        }
        Self(SelectionKey::from((input, k.key.as_str())).0)
    }
}

pub(super) struct SelectionOperator(pub(super) Option<Vec<EditCommand>>);

impl From<(&mut VimInput<'_>, &str)> for SelectionOperator {
    fn from((input, key): (&mut VimInput<'_>, &str)) -> Self {
        Self(match key {
            "d" | "x" => Some(input.visual_op(Operator::Delete)),
            "y" => Some(input.visual_op(Operator::Yank)),
            "u" => Some(input.visual_op(Operator::Lower)),
            "U" => Some(input.visual_op(Operator::Upper)),
            "~" => Some(input.visual_op(Operator::ToggleCase)),
            ">" => Some(input.visual_op(Operator::Indent)),
            "<" => Some(input.visual_op(Operator::Outdent)),
            "c" | "s" => Some({
                if input.mode == EditMode::VisualBlock {
                    input.parser.block_text.clear();
                    input.parser.block_insert = Some(false);
                }
                input.enter_insert();
                vec![input.op(Operator::Change, Target::Selection)]
            }),
            "D" | "X" => Some({
                input.mode = EditMode::VisualLine;
                let cmd = input.op(Operator::Delete, Target::Selection);
                input.mode = EditMode::Normal;
                vec![
                    SetMode(EditMode::VisualLine),
                    cmd,
                    SetMode(EditMode::Normal),
                ]
            }),
            "C" | "S" | "R" => Some({
                input.enter_insert();
                let cmd = input.op(Operator::Change, Target::Selection);
                vec![SetMode(EditMode::VisualLine), cmd]
            }),
            "Y" => Some({
                input.mode = EditMode::Normal;
                let cmd = input.op(Operator::Yank, Target::Selection);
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
                    count: input.take_count(),
                    register: input.take_register(),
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
