use std::path::PathBuf;
use std::str::from_utf8;

use serde::{Deserialize, Serialize};

use crate::dialog::model::{
    DialogError, FileDialogOutcome, FileFilter, OpenFileDialogRequest, SaveFileDialogRequest,
};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LinuxCommandSpec {
    pub(crate) program: String,
    pub(crate) args: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct GVariantQuoted(pub(crate) String);

impl From<&str> for GVariantQuoted {
    fn from(value: &str) -> Self {
        let mut escaped = String::with_capacity(value.len() + 2);
        escaped.push('\'');
        for ch in value.chars() {
            match ch {
                '\\' => escaped.push_str("\\\\"),
                '\'' => escaped.push_str("\\'"),
                '\n' => escaped.push_str("\\n"),
                '\r' => escaped.push_str("\\r"),
                '\t' => escaped.push_str("\\t"),
                '\0' => {}
                other => escaped.push(other),
            }
        }
        escaped.push('\'');
        Self(escaped)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct GVariantByteArray(pub(crate) String);

impl From<&[u8]> for GVariantByteArray {
    fn from(bytes: &[u8]) -> Self {
        let mut out = String::from("b\"");
        for &byte in bytes {
            if byte == 0 {
                continue;
            }
            if byte == b'\\' || byte == b'"' || !(0x20..=0x7e).contains(&byte) {
                out.push_str(&format!("\\x{byte:02x}"));
            } else {
                out.push(byte as char);
            }
        }
        out.push_str("\\x00\"");
        Self(out)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct GVariantFilters(pub(crate) String);

impl From<&[FileFilter]> for GVariantFilters {
    fn from(filters: &[FileFilter]) -> Self {
        let mut entries = Vec::new();
        for filter in filters {
            let mut patterns = Vec::new();
            for ext in &filter.extensions {
                let cleaned = ext.trim().trim_start_matches('*').trim_start_matches('.');
                if !cleaned.is_empty() {
                    let pattern = format!("*.{cleaned}");
                    let quoted = GVariantQuoted::from(pattern.as_str()).0;
                    patterns.push(format!("(uint32 0, {quoted})"));
                }
            }
            if patterns.is_empty() {
                continue;
            }
            let name = GVariantQuoted::from(filter.name.trim()).0;
            entries.push(format!("({name}, [{}])", patterns.join(", ")));
        }
        Self(format!("[{}]", entries.join(", ")))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LinuxPortalOpenCommand(pub(crate) LinuxCommandSpec);

impl From<(&OpenFileDialogRequest, &str)> for LinuxPortalOpenCommand {
    fn from((request, handle_token): (&OpenFileDialogRequest, &str)) -> Self {
        let title = request.title.as_deref().unwrap_or("");
        let token = GVariantQuoted::from(handle_token).0;
        let mut options = vec![
            format!("'handle_token': <{token}>"),
            format!("'multiple': <{}>", request.multiple),
            format!("'directory': <{}>", request.pick_directories),
        ];
        if let Some(dir) = &request.directory {
            let folder = GVariantByteArray::from(dir.to_string_lossy().as_bytes()).0;
            options.push(format!("'current_folder': <{folder}>"));
        }
        if !request.filters.is_empty() {
            let filters = GVariantFilters::from(request.filters.as_slice()).0;
            options.push(format!("'filters': <{filters}>"));
        }
        Self(LinuxCommandSpec {
            program: "gdbus".to_string(),
            args: vec![
                "call".to_string(),
                "--session".to_string(),
                "--dest".to_string(),
                "org.freedesktop.portal.Desktop".to_string(),
                "--object-path".to_string(),
                "/org/freedesktop/portal/desktop".to_string(),
                "--method".to_string(),
                "org.freedesktop.portal.FileChooser.OpenFile".to_string(),
                String::new(),
                title.to_string(),
                format!("{{{}}}", options.join(", ")),
            ],
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LinuxPortalSaveCommand(pub(crate) LinuxCommandSpec);

impl From<(&SaveFileDialogRequest, &str)> for LinuxPortalSaveCommand {
    fn from((request, handle_token): (&SaveFileDialogRequest, &str)) -> Self {
        let title = request.title.as_deref().unwrap_or("");
        let token = GVariantQuoted::from(handle_token).0;
        let mut options = vec![format!("'handle_token': <{token}>")];
        if let Some(name) = &request.default_name {
            let quoted = GVariantQuoted::from(name.as_str()).0;
            options.push(format!("'current_name': <{quoted}>"));
        }
        if let Some(dir) = &request.directory {
            let folder = GVariantByteArray::from(dir.to_string_lossy().as_bytes()).0;
            options.push(format!("'current_folder': <{folder}>"));
        }
        if !request.filters.is_empty() {
            let filters = GVariantFilters::from(request.filters.as_slice()).0;
            options.push(format!("'filters': <{filters}>"));
        }
        Self(LinuxCommandSpec {
            program: "gdbus".to_string(),
            args: vec![
                "call".to_string(),
                "--session".to_string(),
                "--dest".to_string(),
                "org.freedesktop.portal.Desktop".to_string(),
                "--object-path".to_string(),
                "/org/freedesktop/portal/desktop".to_string(),
                "--method".to_string(),
                "org.freedesktop.portal.FileChooser.SaveFile".to_string(),
                String::new(),
                title.to_string(),
                format!("{{{}}}", options.join(", ")),
            ],
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LinuxPortalHandlePath(pub(crate) String);

impl TryFrom<&str> for LinuxPortalHandlePath {
    type Error = DialogError;

    fn try_from(stdout: &str) -> Result<Self, Self::Error> {
        let Some((_, rest)) = stdout.split_once("objectpath '") else {
            return Err(DialogError::PortalProtocol {
                message: format!("missing portal objectpath in `{}`", stdout.trim()),
            });
        };
        let Some((path, _)) = rest.split_once('\'') else {
            return Err(DialogError::PortalProtocol {
                message: "unterminated portal objectpath".to_string(),
            });
        };
        if !path.starts_with('/') {
            return Err(DialogError::PortalProtocol {
                message: format!("invalid portal objectpath `{path}`"),
            });
        }
        Ok(Self(path.to_string()))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LinuxUriList(pub(crate) Vec<PathBuf>);

impl From<&str> for LinuxUriList {
    fn from(raw: &str) -> Self {
        let mut paths = Vec::new();
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some(rest) = trimmed
                .strip_prefix("file://localhost")
                .or_else(|| trimmed.strip_prefix("file://"))
            {
                let mut decoded = Vec::with_capacity(rest.len());
                let bytes = rest.as_bytes();
                let mut idx = 0;
                while idx < bytes.len() {
                    if bytes[idx] == b'%'
                        && let Some(hex_bytes) = bytes.get(idx + 1..idx + 3)
                        && let Ok(hex) = from_utf8(hex_bytes)
                        && let Ok(value) = u8::from_str_radix(hex, 16)
                    {
                        decoded.push(value);
                        idx += 3;
                        continue;
                    }
                    decoded.push(bytes[idx]);
                    idx += 1;
                }
                let path = String::from_utf8_lossy(&decoded).into_owned();
                if !path.is_empty() {
                    paths.push(PathBuf::from(path));
                }
            } else {
                paths.push(PathBuf::from(trimmed));
            }
        }
        Self(paths)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LinuxPortalResponse(pub(crate) FileDialogOutcome);

impl TryFrom<&str> for LinuxPortalResponse {
    type Error = DialogError;

    fn try_from(line: &str) -> Result<Self, Self::Error> {
        let Some((_, payload)) = line.split_once("org.freedesktop.portal.Request.Response") else {
            return Err(DialogError::PortalProtocol {
                message: "not a portal Response signal".to_string(),
            });
        };
        let Some((_, after_prefix)) = payload.split_once("(uint32 ") else {
            return Err(DialogError::PortalProtocol {
                message: "missing portal response code".to_string(),
            });
        };
        let digits: String = after_prefix
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        let code: u32 = digits.parse().map_err(|_| DialogError::PortalProtocol {
            message: "invalid portal response code".to_string(),
        })?;
        if code != 0 {
            return Ok(Self(FileDialogOutcome {
                paths: Vec::new(),
                cancelled: true,
                error: None,
            }));
        }

        let mut uris = Vec::new();
        if let Some((_, mut rest)) = payload.split_once("'uris': <[") {
            while let Some((_, after_open)) = rest.split_once('\'') {
                let mut current = String::new();
                let mut chars = after_open.char_indices();
                let mut closed_at = None;
                while let Some((idx, ch)) = chars.next() {
                    if ch == '\\' {
                        if let Some((_, next)) = chars.next() {
                            current.push(next);
                        }
                    } else if ch == '\'' {
                        closed_at = Some(idx);
                        break;
                    } else {
                        current.push(ch);
                    }
                }
                let Some(end_idx) = closed_at else {
                    break;
                };
                uris.push(current);
                let Some(next_rest) = after_open.get(end_idx + 1..) else {
                    break;
                };
                rest = next_rest;
                if rest.trim_start().starts_with(']') {
                    break;
                }
            }
        }
        let joined = uris.join("\n");
        Ok(Self(FileDialogOutcome {
            paths: LinuxUriList::from(joined.as_str()).0,
            cancelled: false,
            error: None,
        }))
    }
}
