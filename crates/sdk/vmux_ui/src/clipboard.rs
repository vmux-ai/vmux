pub struct Clipboard<'a>(&'a str);

impl<'a> Clipboard<'a> {
    pub fn write(text: &'a str) {
        crate::transport::HostBinding::emit_effect(crate::transport::HostEffect::WriteClipboard {
            text: Self(text).0.to_string(),
        });
    }
}
