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
}

impl From<TuiKeyEvent> for KeyModifiers {
    fn from(event: TuiKeyEvent) -> Self {
        let mut modifiers = Self::from(event.modifiers);
        if matches!(event.code, TuiKeyCode::BackTab) {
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
