use dioxus::html::input_data::MouseButton;
use dioxus::prelude::keyboard_types::{Key, Modifiers};
use dioxus::prelude::{
    InteractionLocation, KeyboardData, ModifiersInteraction, MouseData, WheelData,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct SurfaceKeyModifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub super_key: bool,
}

impl From<Modifiers> for SurfaceKeyModifiers {
    fn from(modifiers: Modifiers) -> Self {
        Self {
            ctrl: modifiers.contains(Modifiers::CONTROL),
            alt: modifiers.contains(Modifiers::ALT),
            shift: modifiers.contains(Modifiers::SHIFT),
            super_key: modifiers.contains(Modifiers::META),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SurfaceKeyCode {
    Char(char),
    Enter,
    Escape,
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
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SurfaceKeyEvent {
    pub code: SurfaceKeyCode,
    pub modifiers: SurfaceKeyModifiers,
    pub repeat: bool,
}

impl From<&KeyboardData> for SurfaceKeyEvent {
    fn from(data: &KeyboardData) -> Self {
        let modifiers = SurfaceKeyModifiers::from(data.modifiers());
        let code = match data.key() {
            Key::Character(text) => {
                let mut chars = text.chars();
                match (chars.next(), chars.next()) {
                    (Some(ch), None) => SurfaceKeyCode::Char(ch),
                    _ => SurfaceKeyCode::Unknown(text),
                }
            }
            Key::Enter => SurfaceKeyCode::Enter,
            Key::Escape => SurfaceKeyCode::Escape,
            Key::Backspace => SurfaceKeyCode::Backspace,
            Key::Tab => {
                if modifiers.shift {
                    SurfaceKeyCode::BackTab
                } else {
                    SurfaceKeyCode::Tab
                }
            }
            Key::ArrowUp => SurfaceKeyCode::Up,
            Key::ArrowDown => SurfaceKeyCode::Down,
            Key::ArrowLeft => SurfaceKeyCode::Left,
            Key::ArrowRight => SurfaceKeyCode::Right,
            Key::Home => SurfaceKeyCode::Home,
            Key::End => SurfaceKeyCode::End,
            Key::PageUp => SurfaceKeyCode::PageUp,
            Key::PageDown => SurfaceKeyCode::PageDown,
            Key::Delete => SurfaceKeyCode::Delete,
            Key::F1 => SurfaceKeyCode::Function(1),
            Key::F2 => SurfaceKeyCode::Function(2),
            Key::F3 => SurfaceKeyCode::Function(3),
            Key::F4 => SurfaceKeyCode::Function(4),
            Key::F5 => SurfaceKeyCode::Function(5),
            Key::F6 => SurfaceKeyCode::Function(6),
            Key::F7 => SurfaceKeyCode::Function(7),
            Key::F8 => SurfaceKeyCode::Function(8),
            Key::F9 => SurfaceKeyCode::Function(9),
            Key::F10 => SurfaceKeyCode::Function(10),
            Key::F11 => SurfaceKeyCode::Function(11),
            Key::F12 => SurfaceKeyCode::Function(12),
            other => SurfaceKeyCode::Unknown(other.to_string()),
        };
        Self {
            code,
            modifiers,
            repeat: data.is_auto_repeating(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SurfacePointerButton {
    Primary,
    Secondary,
    Auxiliary,
}

impl From<Option<MouseButton>> for SurfacePointerButton {
    fn from(button: Option<MouseButton>) -> Self {
        match button {
            Some(MouseButton::Secondary) => Self::Secondary,
            Some(MouseButton::Auxiliary) => Self::Auxiliary,
            _ => Self::Primary,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SurfacePointerKind {
    Down(SurfacePointerButton),
    Up(SurfacePointerButton),
    Move,
    Drag(SurfacePointerButton),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfacePointerEvent {
    pub kind: SurfacePointerKind,
    pub x: f32,
    pub y: f32,
    pub modifiers: SurfaceKeyModifiers,
}

impl From<(&MouseData, SurfacePointerKind)> for SurfacePointerEvent {
    fn from((data, kind): (&MouseData, SurfacePointerKind)) -> Self {
        let coords = data.client_coordinates();
        Self {
            kind,
            x: coords.x as f32,
            y: coords.y as f32,
            modifiers: SurfaceKeyModifiers::from(data.modifiers()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceWheelEvent {
    pub delta_x: f32,
    pub delta_y: f32,
    pub x: f32,
    pub y: f32,
}

impl From<&WheelData> for SurfaceWheelEvent {
    fn from(data: &WheelData) -> Self {
        let delta = data.delta().strip_units();
        let coords = data.client_coordinates();
        Self {
            delta_x: delta.x as f32,
            delta_y: delta.y as f32,
            x: coords.x as f32,
            y: coords.y as f32,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SurfaceTextChange {
    pub value: String,
    pub caret: usize,
}
