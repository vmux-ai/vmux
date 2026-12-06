use super::*;

impl VimInput<'_> {
    pub(super) fn control_shortcut(&mut self, k: &KeyInput) -> Option<Vec<EditCommand>> {
        if !k.mods.ctrl || k.mods.meta || k.mods.alt || self.mode.accepts_text() {
            return None;
        }

        let direction = match k.key.to_ascii_lowercase().as_str() {
            "e" => Some(1),
            "y" => Some(-1),
            _ => None,
        };
        if let Some(direction) = direction {
            let count = self.take_count().min(i32::MAX as usize) as i32;
            self.reset();
            return Some(vec![EditCommand::ScrollViewport(direction * count)]);
        }
        if k.key == "a" || k.key == "x" {
            let count = self.take_count() as i64;
            self.reset();
            let delta = if k.key == "a" { count } else { -count };
            return Some(vec![EditCommand::Increment(delta)]);
        }
        if k.key.eq_ignore_ascii_case("v") {
            self.reset();
            self.mode = if self.mode == EditMode::VisualBlock {
                EditMode::Normal
            } else {
                EditMode::VisualBlock
            };
            return Some(vec![EditCommand::SetMode(self.mode)]);
        }
        if k.key.eq_ignore_ascii_case("o") || k.key == "i" || k.key == "Tab" {
            let count = self.take_count();
            self.reset();
            return Some(vec![EditCommand::JumpList {
                back: k.key.eq_ignore_ascii_case("o"),
                count,
            }]);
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
            self.reset();
            return Some(if self.mode.is_visual() {
                vec![EditCommand::Select(motion)]
            } else {
                vec![EditCommand::Move(motion)]
            });
        }
        None
    }
}
