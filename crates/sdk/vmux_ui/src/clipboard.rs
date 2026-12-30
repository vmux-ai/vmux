use crate::transport::HostEffect;
pub struct Clipboard<'a>(&'a str);

impl<'a> Clipboard<'a> {
    pub fn write(text: &'a str) {
        let _ = bool::from(HostEffect::WriteClipboard {
            text: Self(text).0.to_string(),
        });
    }
}
