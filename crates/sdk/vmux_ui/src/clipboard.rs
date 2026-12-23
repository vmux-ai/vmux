pub struct Clipboard<'a>(&'a str);

impl<'a> Clipboard<'a> {
    pub fn write(text: &'a str) {
        Self(text).apply();
    }

    fn apply(self) {
        let _ = crate::transport::HostBinding::with_current(|host| host.write_to_clipboard(self.0));
    }
}
