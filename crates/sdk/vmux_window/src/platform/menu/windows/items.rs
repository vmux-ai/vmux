use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    VK_BACK, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_F1, VK_F2, VK_F3, VK_F4, VK_F5, VK_F6,
    VK_F7, VK_F8, VK_F9, VK_F10, VK_F11, VK_F12, VK_HOME, VK_LEFT, VK_NEXT, VK_OEM_1, VK_OEM_2,
    VK_OEM_3, VK_OEM_4, VK_OEM_5, VK_OEM_6, VK_OEM_7, VK_OEM_COMMA, VK_OEM_MINUS, VK_OEM_PERIOD,
    VK_OEM_PLUS, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SPACE, VK_TAB, VK_UP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{ACCEL, FALT, FCONTROL, FSHIFT, FVIRTKEY};

use crate::menu::Predefined;
use crate::menu::accelerator::{AcceleratorKey, AcceleratorSpec};

#[derive(Clone, Copy)]
pub(super) struct Win32Accel(pub(super) ACCEL);

impl TryFrom<(AcceleratorSpec, u16)> for Win32Accel {
    type Error = ();

    fn try_from((spec, cmd): (AcceleratorSpec, u16)) -> Result<Self, Self::Error> {
        let mut virt = FVIRTKEY;
        if spec.control || spec.cmd_or_ctrl || spec.command {
            virt |= FCONTROL;
        }
        if spec.alt {
            virt |= FALT;
        }
        if spec.shift {
            virt |= FSHIFT;
        }
        let vk = match spec.key {
            AcceleratorKey::Enter => VK_RETURN,
            AcceleratorKey::Tab => VK_TAB,
            AcceleratorKey::Space => VK_SPACE,
            AcceleratorKey::Escape => VK_ESCAPE,
            AcceleratorKey::Backspace => VK_BACK,
            AcceleratorKey::Delete => VK_DELETE,
            AcceleratorKey::Up => VK_UP,
            AcceleratorKey::Down => VK_DOWN,
            AcceleratorKey::Left => VK_LEFT,
            AcceleratorKey::Right => VK_RIGHT,
            AcceleratorKey::Home => VK_HOME,
            AcceleratorKey::End => VK_END,
            AcceleratorKey::PageUp => VK_PRIOR,
            AcceleratorKey::PageDown => VK_NEXT,
            AcceleratorKey::Function(1) => VK_F1,
            AcceleratorKey::Function(2) => VK_F2,
            AcceleratorKey::Function(3) => VK_F3,
            AcceleratorKey::Function(4) => VK_F4,
            AcceleratorKey::Function(5) => VK_F5,
            AcceleratorKey::Function(6) => VK_F6,
            AcceleratorKey::Function(7) => VK_F7,
            AcceleratorKey::Function(8) => VK_F8,
            AcceleratorKey::Function(9) => VK_F9,
            AcceleratorKey::Function(10) => VK_F10,
            AcceleratorKey::Function(11) => VK_F11,
            AcceleratorKey::Function(12) => VK_F12,
            AcceleratorKey::Function(_) => return Err(()),
            AcceleratorKey::Char(b';') => VK_OEM_1,
            AcceleratorKey::Char(b'+' | b'=') => VK_OEM_PLUS,
            AcceleratorKey::Char(b',') => VK_OEM_COMMA,
            AcceleratorKey::Char(b'-') => VK_OEM_MINUS,
            AcceleratorKey::Char(b'.') => VK_OEM_PERIOD,
            AcceleratorKey::Char(b'/') => VK_OEM_2,
            AcceleratorKey::Char(b'`') => VK_OEM_3,
            AcceleratorKey::Char(b'[') => VK_OEM_4,
            AcceleratorKey::Char(b'\\') => VK_OEM_5,
            AcceleratorKey::Char(b']') => VK_OEM_6,
            AcceleratorKey::Char(b'\'') => VK_OEM_7,
            AcceleratorKey::Char(byte) if byte.is_ascii_alphanumeric() => {
                u16::from(byte.to_ascii_uppercase())
            }
            AcceleratorKey::Char(_) => return Err(()),
        };
        Ok(Self(ACCEL {
            fVirt: virt,
            key: vk,
            cmd,
        }))
    }
}

#[derive(Clone, Copy)]
pub(super) struct Win32PredefinedLabel(pub(super) &'static str);

impl From<Predefined> for Win32PredefinedLabel {
    fn from(kind: Predefined) -> Self {
        let label = match kind {
            Predefined::About => "About",
            Predefined::Undo => "Undo\tCtrl+Z",
            Predefined::Redo => "Redo\tCtrl+Y",
            Predefined::Cut => "Cut\tCtrl+X",
            Predefined::Copy => "Copy\tCtrl+C",
            Predefined::Paste => "Paste\tCtrl+V",
            Predefined::SelectAll => "Select All\tCtrl+A",
            Predefined::Minimize => "Minimize",
            Predefined::Maximize => "Maximize",
            Predefined::Fullscreen => "Fullscreen",
            Predefined::Hide => "Hide",
            Predefined::HideOthers => "Hide Others",
            Predefined::ShowAll => "Show All",
            Predefined::CloseWindow => "Close Window\tAlt+F4",
            Predefined::Quit => "Quit\tAlt+F4",
            Predefined::Services => "Services",
            Predefined::BringAllToFront => "Bring All to Front",
        };
        Self(label)
    }
}
