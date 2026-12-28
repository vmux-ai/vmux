#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AcceleratorKey {
    Char(u8),
    Function(u8),
    Enter,
    Tab,
    Space,
    Escape,
    Backspace,
    Delete,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AcceleratorSpec {
    pub(crate) command: bool,
    pub(crate) control: bool,
    pub(crate) cmd_or_ctrl: bool,
    pub(crate) alt: bool,
    pub(crate) shift: bool,
    pub(crate) key: AcceleratorKey,
}

impl From<AcceleratorSpec> for String {
    fn from(spec: AcceleratorSpec) -> Self {
        let mut out = Self::new();
        for (enabled, label) in [
            (spec.control || spec.cmd_or_ctrl || spec.command, "Ctrl"),
            (spec.alt, "Alt"),
            (spec.shift, "Shift"),
        ] {
            if enabled {
                if !out.is_empty() {
                    out.push('+');
                }
                out.push_str(label);
            }
        }
        if !out.is_empty() {
            out.push('+');
        }
        match spec.key {
            AcceleratorKey::Char(byte) => out.push(char::from(byte).to_ascii_uppercase()),
            AcceleratorKey::Function(num) => out.push_str(&format!("F{num}")),
            AcceleratorKey::Enter => out.push_str("Enter"),
            AcceleratorKey::Tab => out.push_str("Tab"),
            AcceleratorKey::Space => out.push_str("Space"),
            AcceleratorKey::Escape => out.push_str("Esc"),
            AcceleratorKey::Backspace => out.push_str("Backspace"),
            AcceleratorKey::Delete => out.push_str("Del"),
            AcceleratorKey::Up => out.push_str("Up"),
            AcceleratorKey::Down => out.push_str("Down"),
            AcceleratorKey::Left => out.push_str("Left"),
            AcceleratorKey::Right => out.push_str("Right"),
            AcceleratorKey::Home => out.push_str("Home"),
            AcceleratorKey::End => out.push_str("End"),
            AcceleratorKey::PageUp => out.push_str("PgUp"),
            AcceleratorKey::PageDown => out.push_str("PgDn"),
        }
        out
    }
}

impl TryFrom<&str> for AcceleratorSpec {
    type Error = ();

    fn try_from(raw: &str) -> Result<Self, Self::Error> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(());
        }
        let mut parts: Vec<String> = Vec::new();
        if trimmed == "+" {
            parts.push("+".to_string());
        } else if let Some(prefix) = trimmed.strip_suffix("++") {
            for part in prefix.split('+') {
                parts.push(part.trim().to_ascii_lowercase());
            }
            parts.push("+".to_string());
        } else {
            for part in trimmed.split('+') {
                parts.push(part.trim().to_ascii_lowercase());
            }
        }
        let Some(raw_key) = parts.pop() else {
            return Err(());
        };
        if raw_key.is_empty() {
            return Err(());
        }
        let mut command = false;
        let mut control = false;
        let mut cmd_or_ctrl = false;
        let mut alt = false;
        let mut shift = false;
        for modifier in parts {
            match modifier.as_str() {
                "super" | "cmd" | "command" | "meta" | "win" => command = true,
                "ctrl" | "control" => control = true,
                "cmdorctrl" | "commandorcontrol" | "primary" => cmd_or_ctrl = true,
                "alt" | "option" | "opt" => alt = true,
                "shift" => shift = true,
                _ => return Err(()),
            }
        }
        let key = match raw_key.as_str() {
            "enter" | "return" => AcceleratorKey::Enter,
            "tab" => AcceleratorKey::Tab,
            "space" => AcceleratorKey::Space,
            "escape" | "esc" => AcceleratorKey::Escape,
            "backspace" | "back" => AcceleratorKey::Backspace,
            "delete" | "del" => AcceleratorKey::Delete,
            "up" | "arrowup" => AcceleratorKey::Up,
            "down" | "arrowdown" => AcceleratorKey::Down,
            "left" | "arrowleft" => AcceleratorKey::Left,
            "right" | "arrowright" => AcceleratorKey::Right,
            "home" => AcceleratorKey::Home,
            "end" => AcceleratorKey::End,
            "pageup" => AcceleratorKey::PageUp,
            "pagedown" => AcceleratorKey::PageDown,
            "plus" => AcceleratorKey::Char(b'+'),
            "minus" => AcceleratorKey::Char(b'-'),
            "equal" | "equals" => AcceleratorKey::Char(b'='),
            "comma" => AcceleratorKey::Char(b','),
            "period" => AcceleratorKey::Char(b'.'),
            "slash" => AcceleratorKey::Char(b'/'),
            "backslash" => AcceleratorKey::Char(b'\\'),
            "bracketleft" => AcceleratorKey::Char(b'['),
            "bracketright" => AcceleratorKey::Char(b']'),
            "semicolon" => AcceleratorKey::Char(b';'),
            "quote" => AcceleratorKey::Char(b'\''),
            "backquote" => AcceleratorKey::Char(b'`'),
            "f1" => AcceleratorKey::Function(1),
            "f2" => AcceleratorKey::Function(2),
            "f3" => AcceleratorKey::Function(3),
            "f4" => AcceleratorKey::Function(4),
            "f5" => AcceleratorKey::Function(5),
            "f6" => AcceleratorKey::Function(6),
            "f7" => AcceleratorKey::Function(7),
            "f8" => AcceleratorKey::Function(8),
            "f9" => AcceleratorKey::Function(9),
            "f10" => AcceleratorKey::Function(10),
            "f11" => AcceleratorKey::Function(11),
            "f12" => AcceleratorKey::Function(12),
            other => {
                let mut bytes = other.bytes();
                match (bytes.next(), bytes.next()) {
                    (Some(byte), None) if byte.is_ascii_graphic() => AcceleratorKey::Char(byte),
                    _ => return Err(()),
                }
            }
        };
        Ok(Self {
            command,
            control,
            cmd_or_ctrl,
            alt,
            shift,
            key,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{AcceleratorKey, AcceleratorSpec};

    #[test]
    fn parses_modifiers_punctuation_and_named_keys() {
        let quit = AcceleratorSpec::try_from("super+q").expect("super+q");
        assert!(quit.command && !quit.control && !quit.alt && !quit.shift);
        assert_eq!(quit.key, AcceleratorKey::Char(b'q'));
        assert_eq!(String::from(quit), "Ctrl+Q");

        let force = AcceleratorSpec::try_from("alt+super+q").expect("alt+super+q");
        assert!(force.command && force.alt && !force.shift);
        assert_eq!(force.key, AcceleratorKey::Char(b'q'));
        assert_eq!(String::from(force), "Ctrl+Alt+Q");

        let bracket = AcceleratorSpec::try_from("super+shift+]").expect("super+shift+]");
        assert!(bracket.command && bracket.shift);
        assert_eq!(bracket.key, AcceleratorKey::Char(b']'));

        let plus = AcceleratorSpec::try_from("super++").expect("super++");
        assert!(plus.command);
        assert_eq!(plus.key, AcceleratorKey::Char(b'+'));

        let f5 = AcceleratorSpec::try_from("CmdOrCtrl+F5").expect("CmdOrCtrl+F5");
        assert!(f5.cmd_or_ctrl);
        assert_eq!(f5.key, AcceleratorKey::Function(5));
        assert_eq!(String::from(f5), "Ctrl+F5");

        assert!(AcceleratorSpec::try_from("").is_err());
        assert!(AcceleratorSpec::try_from("super+").is_err());
        assert!(AcceleratorSpec::try_from("bogus+q").is_err());
        assert!(AcceleratorSpec::try_from("super+notakey").is_err());
    }
}
