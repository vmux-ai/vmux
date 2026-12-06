pub(crate) struct ClipboardHandle(pub(crate) Option<arboard::Clipboard>);

impl Default for ClipboardHandle {
    fn default() -> Self {
        Self(arboard::Clipboard::new().ok())
    }
}

pub(crate) struct ClipboardIo;

impl ClipboardIo {
    pub(crate) fn read_text(handle: &mut ClipboardHandle) -> Option<String> {
        handle.0.as_mut()?.get_text().ok()
    }

    pub(crate) fn write_text(handle: &mut ClipboardHandle, text: String) -> bool {
        let Some(clipboard) = handle.0.as_mut() else {
            return false;
        };
        clipboard.set_text(text).is_ok()
    }
}
