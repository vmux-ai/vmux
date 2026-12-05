pub(crate) struct ClipboardHandle(pub(crate) Option<arboard::Clipboard>);

impl Default for ClipboardHandle {
    fn default() -> Self {
        Self(arboard::Clipboard::new().ok())
    }
}

impl ClipboardHandle {
    pub(crate) fn read(&mut self) -> Option<String> {
        self.0.as_mut()?.get_text().ok()
    }

    pub(crate) fn write(&mut self, text: String) -> bool {
        let Some(clipboard) = self.0.as_mut() else {
            return false;
        };
        clipboard.set_text(text).is_ok()
    }
}
