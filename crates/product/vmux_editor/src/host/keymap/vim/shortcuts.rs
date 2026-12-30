use super::*;

pub(super) struct ControlChord(pub(super) Option<Vec<EditCommand>>);

impl From<(&mut VimInput<'_>, &KeyInput)> for ControlChord {
    fn from((input, k): (&mut VimInput<'_>, &KeyInput)) -> Self {
        if !k.mods.ctrl
            || k.mods.meta
            || k.mods.alt
            || matches!(input.mode, EditMode::Insert | EditMode::Replace)
        {
            return Self(None);
        }

        let direction = match k.key.to_ascii_lowercase().as_str() {
            "e" => Some(1),
            "y" => Some(-1),
            _ => None,
        };
        if let Some(direction) = direction {
            let count = input
                .parser
                .count
                .take()
                .unwrap_or(1)
                .min(i32::MAX as usize) as i32;
            let () = From::from(&mut *input.parser);
            return Self(Some(vec![EditCommand::ScrollViewport(direction * count)]));
        }
        if k.key == "a" || k.key == "x" {
            let count = input.parser.count.take().unwrap_or(1) as i64;
            let () = From::from(&mut *input.parser);
            let delta = if k.key == "a" { count } else { -count };
            return Self(Some(vec![EditCommand::Increment(delta)]));
        }
        if k.key.eq_ignore_ascii_case("v") {
            let () = From::from(&mut *input.parser);
            input.mode = if input.mode == EditMode::VisualBlock {
                EditMode::Normal
            } else {
                EditMode::VisualBlock
            };
            return Self(Some(vec![EditCommand::SetMode(input.mode)]));
        }
        if k.key.eq_ignore_ascii_case("o") || k.key == "i" || k.key == "Tab" {
            let count = input.parser.count.take().unwrap_or(1);
            let () = From::from(&mut *input.parser);
            return Self(Some(vec![EditCommand::JumpList {
                back: k.key.eq_ignore_ascii_case("o"),
                count,
            }]));
        }
        let motion = match k.key.to_ascii_lowercase().as_str() {
            "n" => Some(Motion::Down),
            "p" => Some(Motion::Up),
            "d" => Some(Motion::HalfPageDown),
            "u" => Some(Motion::HalfPageUp),
            "f" => Some(Motion::PageDown),
            "b" => Some(Motion::PageUp),
            _ => None,
        };
        if let Some(motion) = motion {
            let () = From::from(&mut *input.parser);
            return Self(Some(
                if matches!(
                    input.mode,
                    EditMode::Visual | EditMode::VisualLine | EditMode::VisualBlock
                ) {
                    vec![EditCommand::Select(motion)]
                } else {
                    vec![EditCommand::Move(motion)]
                },
            ));
        }
        Self(None)
    }
}
