pub(super) struct BrowserKey(String);

impl BrowserKey {
    pub(super) fn new(key: impl Into<String>) -> Self {
        Self(key.into())
    }

    pub(super) fn hid_code(&self) -> Option<u16> {
        match self.0.as_str() {
            "Enter" => Some(40),
            "Escape" => Some(41),
            "Backspace" => Some(42),
            "Tab" => Some(43),
            "ArrowRight" => Some(79),
            "ArrowLeft" => Some(80),
            "ArrowDown" => Some(81),
            "ArrowUp" => Some(82),
            _ => None,
        }
    }

    pub(super) fn text(&self) -> Option<String> {
        let mut chars = self.0.chars();
        let character = chars.next()?;
        if chars.next().is_some() {
            return None;
        }
        Some(character.to_string())
    }
}

pub(super) struct BrowserCode(String);

impl BrowserCode {
    pub(super) fn new(code: impl Into<String>) -> Self {
        Self(code.into())
    }

    pub(super) fn hid_code(&self) -> Option<u16> {
        match self.0.as_str() {
            "KeyA" => Some(4),
            "KeyB" => Some(5),
            "KeyC" => Some(6),
            "KeyD" => Some(7),
            "KeyE" => Some(8),
            "KeyF" => Some(9),
            "KeyG" => Some(10),
            "KeyH" => Some(11),
            "KeyI" => Some(12),
            "KeyJ" => Some(13),
            "KeyK" => Some(14),
            "KeyL" => Some(15),
            "KeyM" => Some(16),
            "KeyN" => Some(17),
            "KeyO" => Some(18),
            "KeyP" => Some(19),
            "KeyQ" => Some(20),
            "KeyR" => Some(21),
            "KeyS" => Some(22),
            "KeyT" => Some(23),
            "KeyU" => Some(24),
            "KeyV" => Some(25),
            "KeyW" => Some(26),
            "KeyX" => Some(27),
            "KeyY" => Some(28),
            "KeyZ" => Some(29),
            "Digit1" => Some(30),
            "Digit2" => Some(31),
            "Digit3" => Some(32),
            "Digit4" => Some(33),
            "Digit5" => Some(34),
            "Digit6" => Some(35),
            "Digit7" => Some(36),
            "Digit8" => Some(37),
            "Digit9" => Some(38),
            "Digit0" => Some(39),
            "Enter" => Some(40),
            "Escape" => Some(41),
            "Backspace" => Some(42),
            "Tab" => Some(43),
            "Space" => Some(44),
            "Minus" => Some(45),
            "Equal" => Some(46),
            "BracketLeft" => Some(47),
            "BracketRight" => Some(48),
            "Backslash" => Some(49),
            "Semicolon" => Some(51),
            "Quote" => Some(52),
            "Backquote" => Some(53),
            "Comma" => Some(54),
            "Period" => Some(55),
            "Slash" => Some(56),
            "CapsLock" => Some(57),
            "F1" => Some(58),
            "F2" => Some(59),
            "F3" => Some(60),
            "F4" => Some(61),
            "F5" => Some(62),
            "F6" => Some(63),
            "F7" => Some(64),
            "F8" => Some(65),
            "F9" => Some(66),
            "F10" => Some(67),
            "F11" => Some(68),
            "F12" => Some(69),
            "Home" => Some(74),
            "PageUp" => Some(75),
            "Delete" => Some(76),
            "End" => Some(77),
            "PageDown" => Some(78),
            "ArrowRight" => Some(79),
            "ArrowLeft" => Some(80),
            "ArrowDown" => Some(81),
            "ArrowUp" => Some(82),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::SimulatorKeyModifiers;

    #[test]
    fn browser_keys_map_to_hid_codes_or_text() {
        assert_eq!(BrowserKey::new("Enter").hid_code(), Some(40));
        assert_eq!(BrowserKey::new("ArrowUp").hid_code(), Some(82));
        assert_eq!(BrowserKey::new("a").text().as_deref(), Some("a"));
        assert_eq!(BrowserKey::new("あ").text().as_deref(), Some("あ"));
        assert_eq!(BrowserKey::new("Shift").text(), None);
    }

    #[test]
    fn browser_codes_map_to_modified_hid_keys() {
        assert_eq!(BrowserCode::new("KeyA").hid_code(), Some(4));
        assert_eq!(BrowserCode::new("ArrowLeft").hid_code(), Some(80));
        assert_eq!(BrowserCode::new("F13").hid_code(), None);

        let modifiers = SimulatorKeyModifiers {
            shift: true,
            meta: true,
            ..Default::default()
        };
        assert_eq!(modifiers.hid_codes(), vec![225, 227]);
    }
}
