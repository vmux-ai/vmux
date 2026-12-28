use bevy_ecs::prelude::Message;
use vmux_api::input::KeyModifiers;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct TuiKeyModifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub super_key: bool,
}

impl From<TuiKeyModifiers> for KeyModifiers {
    fn from(value: TuiKeyModifiers) -> Self {
        Self {
            ctrl: value.ctrl,
            shift: value.shift,
            alt: value.alt,
            super_key: value.super_key,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TuiKeyCode {
    Char(char),
    Enter,
    Esc,
    Backspace,
    Tab,
    BackTab,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Delete,
    Function(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TuiKeyEvent {
    pub code: TuiKeyCode,
    pub modifiers: TuiKeyModifiers,
    pub repeat: bool,
}

impl TuiKeyEvent {
    pub fn new(code: TuiKeyCode) -> Self {
        Self {
            code,
            modifiers: TuiKeyModifiers::default(),
            repeat: false,
        }
    }

    pub fn with_modifiers(code: TuiKeyCode, modifiers: TuiKeyModifiers) -> Self {
        Self {
            code,
            modifiers,
            repeat: false,
        }
    }

    pub fn is_ctrl_c(&self) -> bool {
        self.modifiers.ctrl && matches!(self.code, TuiKeyCode::Char('c' | 'C'))
    }

    pub fn web_key(&self) -> String {
        match self.code {
            TuiKeyCode::Char(' ') => " ".to_string(),
            TuiKeyCode::Char(ch) => ch.to_string(),
            TuiKeyCode::Enter => "Enter".to_string(),
            TuiKeyCode::Esc => "Escape".to_string(),
            TuiKeyCode::Backspace => "Backspace".to_string(),
            TuiKeyCode::Tab | TuiKeyCode::BackTab => "Tab".to_string(),
            TuiKeyCode::Up => "ArrowUp".to_string(),
            TuiKeyCode::Down => "ArrowDown".to_string(),
            TuiKeyCode::Left => "ArrowLeft".to_string(),
            TuiKeyCode::Right => "ArrowRight".to_string(),
            TuiKeyCode::Home => "Home".to_string(),
            TuiKeyCode::End => "End".to_string(),
            TuiKeyCode::PageUp => "PageUp".to_string(),
            TuiKeyCode::PageDown => "PageDown".to_string(),
            TuiKeyCode::Delete => "Delete".to_string(),
            TuiKeyCode::Function(number) => format!("F{number}"),
        }
    }

    pub fn web_code(&self) -> String {
        match self.code {
            TuiKeyCode::Char(' ') => "Space".to_string(),
            TuiKeyCode::Char(ch) if ch.is_ascii_alphabetic() => {
                format!("Key{}", ch.to_ascii_uppercase())
            }
            TuiKeyCode::Char(ch) if ch.is_ascii_digit() => format!("Digit{ch}"),
            _ => self.web_key(),
        }
    }

    pub fn effective_modifiers(&self) -> KeyModifiers {
        let mut modifiers = KeyModifiers::from(self.modifiers);
        if matches!(self.code, TuiKeyCode::BackTab) {
            modifiers.shift = true;
        }
        modifiers
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TuiMouseButton {
    Left,
    Right,
    Middle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TuiMouseKind {
    Down(TuiMouseButton),
    Up(TuiMouseButton),
    Drag(TuiMouseButton),
    Move,
    ScrollUp,
    ScrollDown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TuiMouseEvent {
    pub kind: TuiMouseKind,
    pub col: u16,
    pub row: u16,
    pub modifiers: TuiKeyModifiers,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub enum TuiTerminalInput {
    Key(TuiKeyEvent),
    Mouse(TuiMouseEvent),
    Paste(String),
    Resize { cols: u16, rows: u16 },
    FocusGained,
    FocusLost,
    Interrupt,
}
