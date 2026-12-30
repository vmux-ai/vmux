use crate::event::{
    SimulatorInputKeyRequest, SimulatorInputModifiedKeyRequest, SimulatorInputTextRequest,
    SimulatorKeyModifiers,
};

impl TryFrom<&str> for SimulatorInputKeyRequest {
    type Error = ();

    fn try_from(key: &str) -> Result<Self, Self::Error> {
        let code = match key {
            "Enter" => 40,
            "Escape" => 41,
            "Backspace" => 42,
            "Tab" => 43,
            "ArrowRight" => 79,
            "ArrowLeft" => 80,
            "ArrowDown" => 81,
            "ArrowUp" => 82,
            _ => return Err(()),
        };
        Ok(Self { code })
    }
}

impl TryFrom<&str> for SimulatorInputTextRequest {
    type Error = ();

    fn try_from(key: &str) -> Result<Self, Self::Error> {
        let mut chars = key.chars();
        let character = chars.next().ok_or(())?;
        if chars.next().is_some() {
            return Err(());
        }
        Ok(Self {
            text: character.to_string(),
        })
    }
}

impl TryFrom<(&str, SimulatorKeyModifiers)> for SimulatorInputModifiedKeyRequest {
    type Error = ();

    fn try_from((code, modifiers): (&str, SimulatorKeyModifiers)) -> Result<Self, Self::Error> {
        let code = match code {
            "KeyA" => 4,
            "KeyB" => 5,
            "KeyC" => 6,
            "KeyD" => 7,
            "KeyE" => 8,
            "KeyF" => 9,
            "KeyG" => 10,
            "KeyH" => 11,
            "KeyI" => 12,
            "KeyJ" => 13,
            "KeyK" => 14,
            "KeyL" => 15,
            "KeyM" => 16,
            "KeyN" => 17,
            "KeyO" => 18,
            "KeyP" => 19,
            "KeyQ" => 20,
            "KeyR" => 21,
            "KeyS" => 22,
            "KeyT" => 23,
            "KeyU" => 24,
            "KeyV" => 25,
            "KeyW" => 26,
            "KeyX" => 27,
            "KeyY" => 28,
            "KeyZ" => 29,
            "Digit1" => 30,
            "Digit2" => 31,
            "Digit3" => 32,
            "Digit4" => 33,
            "Digit5" => 34,
            "Digit6" => 35,
            "Digit7" => 36,
            "Digit8" => 37,
            "Digit9" => 38,
            "Digit0" => 39,
            "Enter" => 40,
            "Escape" => 41,
            "Backspace" => 42,
            "Tab" => 43,
            "Space" => 44,
            "Minus" => 45,
            "Equal" => 46,
            "BracketLeft" => 47,
            "BracketRight" => 48,
            "Backslash" => 49,
            "Semicolon" => 51,
            "Quote" => 52,
            "Backquote" => 53,
            "Comma" => 54,
            "Period" => 55,
            "Slash" => 56,
            "CapsLock" => 57,
            "F1" => 58,
            "F2" => 59,
            "F3" => 60,
            "F4" => 61,
            "F5" => 62,
            "F6" => 63,
            "F7" => 64,
            "F8" => 65,
            "F9" => 66,
            "F10" => 67,
            "F11" => 68,
            "F12" => 69,
            "Home" => 74,
            "PageUp" => 75,
            "Delete" => 76,
            "End" => 77,
            "PageDown" => 78,
            "ArrowRight" => 79,
            "ArrowLeft" => 80,
            "ArrowDown" => 81,
            "ArrowUp" => 82,
            _ => return Err(()),
        };
        Ok(Self { code, modifiers })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_keys_map_to_hid_codes_or_text() {
        assert_eq!(
            SimulatorInputKeyRequest::try_from("Enter").map(|r| r.code),
            Ok(40)
        );
        assert_eq!(
            SimulatorInputKeyRequest::try_from("ArrowUp").map(|r| r.code),
            Ok(82)
        );
        assert_eq!(
            SimulatorInputTextRequest::try_from("a")
                .ok()
                .map(|r| r.text),
            Some("a".to_string())
        );
        assert_eq!(
            SimulatorInputTextRequest::try_from("あ")
                .ok()
                .map(|r| r.text),
            Some("あ".to_string())
        );
        assert_eq!(SimulatorInputTextRequest::try_from("Shift"), Err(()));
    }

    #[test]
    fn browser_codes_map_to_modified_hid_keys() {
        let modifiers = SimulatorKeyModifiers {
            shift: true,
            meta: true,
            ..Default::default()
        };
        assert_eq!(
            SimulatorInputModifiedKeyRequest::try_from(("KeyA", modifiers)).map(|r| r.code),
            Ok(4)
        );
        assert_eq!(
            SimulatorInputModifiedKeyRequest::try_from(("ArrowLeft", modifiers)).map(|r| r.code),
            Ok(80)
        );
        assert_eq!(
            SimulatorInputModifiedKeyRequest::try_from(("F13", modifiers)),
            Err(())
        );
        assert_eq!(Vec::<u8>::from(modifiers), vec![225, 227]);
    }
}
