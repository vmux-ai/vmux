use crate::hotkey::model::HotkeyChord;

pub(crate) const PRIMARY_MODIFIER_IS_SUPER: bool = false;

#[derive(Debug)]
pub(crate) struct NativeHotkeyHandle;

impl TryFrom<(HotkeyChord, u32)> for NativeHotkeyHandle {
    type Error = String;

    fn try_from(_spec: (HotkeyChord, u32)) -> Result<Self, Self::Error> {
        Err("native global hotkeys are not supported on this platform".to_string())
    }
}

impl Drop for NativeHotkeyHandle {
    fn drop(&mut self) {}
}
