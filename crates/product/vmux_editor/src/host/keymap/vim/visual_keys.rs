use super::visual_ops::SelectionOperator;
use super::*;

pub(super) struct SelectionKey(pub(super) Vec<EditCommand>);

impl From<(&mut VimInput<'_>, &str)> for SelectionKey {
    fn from((input, key): (&mut VimInput<'_>, &str)) -> Self {
        if let Some(commands) = SelectionOperator::from((&mut *input, key)).0 {
            return Self(commands);
        }
        Self(match key {
            "G" => {
                if let Some(n) = input.parser.count.take() {
                    vec![Select(Motion::GotoLine(n.saturating_sub(1) as u32))]
                } else {
                    vec![Select(Motion::DocEnd)]
                }
            }
            "g" => {
                input.parser.g_pending = true;
                vec![]
            }
            "|" => {
                let col = input.parser.count.take().unwrap_or(1);
                vec![Select(Motion::Column(col))]
            }
            "\"" => {
                input.parser.register_pending = true;
                vec![]
            }
            "r" => {
                input.parser.replace_pending = true;
                vec![]
            }
            "i" | "a" => {
                input.parser.pending_object = Some(if key == "i" {
                    ObjectScope::Inner
                } else {
                    ObjectScope::Around
                });
                vec![]
            }
            "o" => vec![SwapSelectionEnds],
            "v" => {
                input.mode = if input.mode == EditMode::Visual {
                    EditMode::Normal
                } else {
                    EditMode::Visual
                };
                vec![SetMode(input.mode)]
            }
            "V" => {
                input.mode = if input.mode == EditMode::VisualLine {
                    EditMode::Normal
                } else {
                    EditMode::VisualLine
                };
                vec![SetMode(input.mode)]
            }
            "Escape" => {
                let () = From::from(&mut *input.parser);
                input.mode = EditMode::Normal;
                vec![SetMode(EditMode::Normal)]
            }
            _ => vec![],
        })
    }
}

pub(super) struct VisualOp(pub(super) Vec<EditCommand>);

impl From<(&mut VimInput<'_>, Operator)> for VisualOp {
    fn from((input, operator): (&mut VimInput<'_>, Operator)) -> Self {
        input.mode = EditMode::Normal;
        let cmd = EditCommand::from((input, operator, Target::Selection));
        Self(vec![cmd, EditCommand::SetMode(EditMode::Normal)])
    }
}
