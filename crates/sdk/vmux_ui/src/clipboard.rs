pub struct Clipboard<'a>(&'a str);

impl<'a> Clipboard<'a> {
    pub fn write(text: &'a str) {
        Self(text).apply();
    }

    fn apply(self) {
        crate::transport::HostBinding::emit_effect(crate::transport::HostEffect::WriteClipboard {
            text: self.0.to_string(),
        });
    }
}
