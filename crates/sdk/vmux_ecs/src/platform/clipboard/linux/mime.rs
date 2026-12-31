use std::path::Path;
use std::str;

use super::super::Clipboard;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct MimeOfferings(pub(super) String);

impl From<Vec<u8>> for MimeOfferings {
    fn from(bytes: Vec<u8>) -> Self {
        Self(String::from_utf8_lossy(&bytes).into_owned())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct UriListImagePath(pub(super) String);

impl TryFrom<&str> for UriListImagePath {
    type Error = ();

    fn try_from(uri_list: &str) -> Result<Self, Self::Error> {
        for raw_line in uri_list.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let raw_path = if let Some(rest) = line.strip_prefix("file://localhost/") {
                format!("/{rest}")
            } else if let Some(rest) = line.strip_prefix("file://") {
                if !rest.starts_with('/') {
                    continue;
                }
                rest.to_owned()
            } else {
                continue;
            };
            let bytes = raw_path.as_bytes();
            let mut decoded = Vec::with_capacity(bytes.len());
            let mut index = 0;
            while index < bytes.len() {
                if bytes[index] == b'%'
                    && index + 2 < bytes.len()
                    && let Ok(hex) = str::from_utf8(&bytes[index + 1..index + 3])
                    && let Ok(value) = u8::from_str_radix(hex, 16)
                {
                    decoded.push(value);
                    index += 3;
                    continue;
                }
                decoded.push(bytes[index]);
                index += 1;
            }
            let Ok(path_str) = String::from_utf8(decoded) else {
                continue;
            };
            if Clipboard::is_image_path(Path::new(&path_str)) {
                return Ok(Self(path_str));
            }
        }
        Err(())
    }
}
