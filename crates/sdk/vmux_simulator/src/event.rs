#[vmux_api::contract(Copy, Default)]
pub struct Touch {
    pub phase: TouchPhase,
    pub x: f32,
    pub y: f32,
}

#[vmux_api::contract(Copy, Default, Eq)]
pub enum TouchPhase {
    #[default]
    Down,
    Move,
    Up,
    Cancel,
    Tap,
}

#[vmux_api::contract(Copy, Default, Eq)]
pub struct KeyModifiers {
    pub control: bool,
    pub shift: bool,
    pub alt: bool,
    pub meta: bool,
}

#[vmux_api::contract(Copy, Eq)]
pub enum HardwareButton {
    Home,
    Lock,
    Siri,
}

#[vmux_api::contract(Copy, Eq)]
pub enum ClipboardOperation {
    Copy,
    Cut,
    Paste,
    SelectAll,
}

impl From<HardwareButton> for &'static str {
    fn from(button: HardwareButton) -> Self {
        match button {
            HardwareButton::Home => "home",
            HardwareButton::Lock => "lock",
            HardwareButton::Siri => "siri",
        }
    }
}

impl From<KeyModifiers> for Vec<u8> {
    fn from(modifiers: KeyModifiers) -> Self {
        let mut codes = Self::with_capacity(4);
        if modifiers.control {
            codes.push(224);
        }
        if modifiers.shift {
            codes.push(225);
        }
        if modifiers.alt {
            codes.push(226);
        }
        if modifiers.meta {
            codes.push(227);
        }
        codes
    }
}
