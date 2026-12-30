use crate::transport::HostEffect;

pub struct Clipboard<'a>(pub &'a str);

impl From<Clipboard<'_>> for HostEffect {
    fn from(clipboard: Clipboard<'_>) -> Self {
        Self::WriteClipboard {
            text: clipboard.0.to_string(),
        }
    }
}
