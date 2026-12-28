use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::dialog::model::{
    AlertDialogOutcome, AlertDialogRequest, AlertKind, DialogError, FileFilter,
    OpenFileDialogRequest, SaveFileDialogRequest,
};

pub(crate) const OFN_OVERWRITEPROMPT: u32 = 0x0000_0002;
pub(crate) const OFN_HIDEREADONLY: u32 = 0x0000_0004;
pub(crate) const OFN_NOCHANGEDIR: u32 = 0x0000_0008;
pub(crate) const OFN_ALLOWMULTISELECT: u32 = 0x0000_0200;
pub(crate) const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
pub(crate) const OFN_FILEMUSTEXIST: u32 = 0x0000_1000;
pub(crate) const OFN_EXPLORER: u32 = 0x0008_0000;

pub(crate) const MB_OK: u32 = 0x0000_0000;
pub(crate) const MB_OKCANCEL: u32 = 0x0000_0001;
pub(crate) const MB_YESNOCANCEL: u32 = 0x0000_0003;
pub(crate) const MB_YESNO: u32 = 0x0000_0004;
pub(crate) const MB_ICONERROR: u32 = 0x0000_0010;
pub(crate) const MB_ICONWARNING: u32 = 0x0000_0030;
pub(crate) const MB_ICONINFORMATION: u32 = 0x0000_0040;

pub(crate) const IDOK: i32 = 1;
pub(crate) const IDCANCEL: i32 = 2;
pub(crate) const IDYES: i32 = 6;
pub(crate) const IDNO: i32 = 7;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Win32WideString(pub(crate) Vec<u16>);

impl From<&str> for Win32WideString {
    fn from(value: &str) -> Self {
        let mut units: Vec<u16> = value.encode_utf16().filter(|&unit| unit != 0).collect();
        units.push(0);
        Self(units)
    }
}

impl From<&Path> for Win32WideString {
    fn from(path: &Path) -> Self {
        let text = path.to_string_lossy();
        Self::from(text.as_ref())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Win32FilterBuffer(pub(crate) Vec<u16>);

impl From<&[FileFilter]> for Win32FilterBuffer {
    fn from(filters: &[FileFilter]) -> Self {
        let mut units = Vec::new();
        for filter in filters {
            let mut patterns = Vec::with_capacity(filter.extensions.len());
            for raw in &filter.extensions {
                let cleaned = raw.trim().trim_start_matches('*').trim_start_matches('.');
                if !cleaned.is_empty() {
                    patterns.push(format!("*.{cleaned}"));
                }
            }
            if patterns.is_empty() {
                continue;
            }
            let display_patterns = patterns.join("; ");
            let match_patterns = patterns.join(";");
            let label = format!("{} ({display_patterns})", filter.name.trim());
            units.extend(label.encode_utf16().filter(|&unit| unit != 0));
            units.push(0);
            units.extend(match_patterns.encode_utf16().filter(|&unit| unit != 0));
            units.push(0);
        }
        if !units.is_empty() {
            units.push(0);
        }
        Self(units)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Win32FileSelection(pub(crate) Vec<PathBuf>);

impl From<&[u16]> for Win32FileSelection {
    fn from(buffer: &[u16]) -> Self {
        let mut segments = Vec::new();
        let mut start = 0;
        while start < buffer.len() {
            let Some(offset) = buffer[start..].iter().position(|&unit| unit == 0) else {
                if start < buffer.len() {
                    segments.push(String::from_utf16_lossy(&buffer[start..]));
                }
                break;
            };
            if offset == 0 {
                break;
            }
            segments.push(String::from_utf16_lossy(&buffer[start..start + offset]));
            start += offset + 1;
        }

        if segments.is_empty() {
            return Self(Vec::new());
        }
        if segments.len() == 1 {
            return Self(vec![PathBuf::from(&segments[0])]);
        }

        let directory = &segments[0];
        let separator = if directory.ends_with('\\') || directory.ends_with('/') {
            ""
        } else if directory.contains('\\') {
            "\\"
        } else {
            "/"
        };
        let mut paths = Vec::with_capacity(segments.len() - 1);
        for name in &segments[1..] {
            paths.push(PathBuf::from(format!("{directory}{separator}{name}")));
        }
        Self(paths)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Win32SinglePath(pub(crate) Option<PathBuf>);

impl From<&[u16]> for Win32SinglePath {
    fn from(buffer: &[u16]) -> Self {
        let len = buffer
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(buffer.len());
        if len == 0 {
            return Self(None);
        }
        Self(Some(PathBuf::from(String::from_utf16_lossy(
            &buffer[..len],
        ))))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Win32BufferSeed(pub(crate) Vec<u16>);

impl From<(Option<&str>, usize)> for Win32BufferSeed {
    fn from((default_name, capacity): (Option<&str>, usize)) -> Self {
        let size = capacity.max(260);
        let mut buffer = vec![0u16; size];
        if let Some(name) = default_name {
            let encoded: Vec<u16> = name.encode_utf16().filter(|&unit| unit != 0).collect();
            let copy_len = encoded.len().min(size - 1);
            buffer[..copy_len].copy_from_slice(&encoded[..copy_len]);
        }
        Self(buffer)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Win32OpenFlags(pub(crate) u32);

impl From<&OpenFileDialogRequest> for Win32OpenFlags {
    fn from(request: &OpenFileDialogRequest) -> Self {
        let mut flags = OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
        if request.multiple {
            flags |= OFN_ALLOWMULTISELECT;
        }
        Self(flags)
    }
}

impl From<&SaveFileDialogRequest> for Win32OpenFlags {
    fn from(_request: &SaveFileDialogRequest) -> Self {
        Self(
            OFN_EXPLORER
                | OFN_PATHMUSTEXIST
                | OFN_OVERWRITEPROMPT
                | OFN_HIDEREADONLY
                | OFN_NOCHANGEDIR,
        )
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Win32AlertPlan {
    pub(crate) flags: u32,
    pub(crate) button_map: Vec<(i32, usize)>,
}

impl From<&AlertDialogRequest> for Win32AlertPlan {
    fn from(request: &AlertDialogRequest) -> Self {
        let icon = match request.kind {
            AlertKind::Info => MB_ICONINFORMATION,
            AlertKind::Warning => MB_ICONWARNING,
            AlertKind::Error => MB_ICONERROR,
        };
        let (buttons, button_map) = match request.buttons.len() {
            0 | 1 => (MB_OK, vec![(IDOK, 0)]),
            2 => {
                let first = request.buttons[0].trim().to_ascii_lowercase();
                let second = request.buttons[1].trim().to_ascii_lowercase();
                if first == "yes" || second == "no" {
                    (MB_YESNO, vec![(IDYES, 0), (IDNO, 1)])
                } else {
                    (MB_OKCANCEL, vec![(IDOK, 0), (IDCANCEL, 1)])
                }
            }
            _ => (MB_YESNOCANCEL, vec![(IDYES, 0), (IDNO, 1), (IDCANCEL, 2)]),
        };
        Self {
            flags: icon | buttons,
            button_map,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Win32AlertResult(pub(crate) AlertDialogOutcome);

impl From<(&Win32AlertPlan, i32)> for Win32AlertResult {
    fn from((plan, code): (&Win32AlertPlan, i32)) -> Self {
        if code == 0 {
            return Self(AlertDialogOutcome {
                button_index: None,
                cancelled: false,
                error: Some(DialogError::PlatformFailed {
                    operation: "MessageBoxW".to_string(),
                    message: "returned 0".to_string(),
                }),
            });
        }
        if let Some(&(_, index)) = plan.button_map.iter().find(|&&(id, _)| id == code) {
            return Self(AlertDialogOutcome {
                button_index: Some(index),
                cancelled: false,
                error: None,
            });
        }
        if code == IDCANCEL {
            return Self(AlertDialogOutcome {
                button_index: None,
                cancelled: true,
                error: None,
            });
        }
        Self(AlertDialogOutcome {
            button_index: None,
            cancelled: false,
            error: Some(DialogError::PlatformFailed {
                operation: "MessageBoxW".to_string(),
                message: format!("returned unexpected code {code}"),
            }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dialog::model::DialogId;

    #[test]
    fn builds_double_nul_utf16_filter_string() {
        let filters = vec![
            FileFilter {
                name: "Rust".to_string(),
                extensions: vec!["rs".to_string()],
            },
            FileFilter {
                name: "Config".to_string(),
                extensions: vec!["toml".to_string(), "ron".to_string()],
            },
        ];
        let encoded = Win32FilterBuffer::from(filters.as_slice());
        let expected: Vec<u16> = "Rust (*.rs)\0*.rs\0Config (*.toml; *.ron)\0*.toml;*.ron\0\0"
            .encode_utf16()
            .collect();
        assert_eq!(encoded.0, expected);
        assert!(Win32FilterBuffer::from(&[][..]).0.is_empty());
    }

    #[test]
    fn parses_single_and_multi_select_win32_buffers() {
        let single: Vec<u16> = "C:\\Users\\dev\\main.rs\0\0".encode_utf16().collect();
        assert_eq!(
            Win32FileSelection::from(single.as_slice()).0,
            vec![PathBuf::from("C:\\Users\\dev\\main.rs")]
        );

        let multi: Vec<u16> = "C:\\Users\\dev\0a.rs\0b.rs\0\0".encode_utf16().collect();
        assert_eq!(
            Win32FileSelection::from(multi.as_slice()).0,
            vec![
                PathBuf::from("C:\\Users\\dev\\a.rs"),
                PathBuf::from("C:\\Users\\dev\\b.rs"),
            ]
        );

        let root_multi: Vec<u16> = "C:\\\0notes.txt\0todo.md\0\0".encode_utf16().collect();
        assert_eq!(
            Win32FileSelection::from(root_multi.as_slice()).0,
            vec![PathBuf::from("C:\\notes.txt"), PathBuf::from("C:\\todo.md")]
        );

        assert!(Win32FileSelection::from(&[0u16, 0u16][..]).0.is_empty());
    }

    #[test]
    fn strips_embedded_nuls_and_seeds_save_buffer() {
        let wide = Win32WideString::from("bad\0name");
        assert_eq!(wide.0, "badname\0".encode_utf16().collect::<Vec<u16>>());

        let seeded = Win32BufferSeed::from((Some("export.json"), 300));
        assert_eq!(seeded.0.len(), 300);
        assert_eq!(
            Win32SinglePath::from(seeded.0.as_slice()).0,
            Some(PathBuf::from("export.json"))
        );
    }

    #[test]
    fn maps_open_save_flags_and_alert_button_plans() {
        let open = OpenFileDialogRequest {
            id: DialogId(1),
            multiple: true,
            ..Default::default()
        };
        let open_flags = Win32OpenFlags::from(&open).0;
        assert_ne!(open_flags & OFN_ALLOWMULTISELECT, 0);
        assert_ne!(open_flags & OFN_EXPLORER, 0);

        let save_flags = Win32OpenFlags::from(&SaveFileDialogRequest::default()).0;
        assert_ne!(save_flags & OFN_OVERWRITEPROMPT, 0);

        let yes_no = Win32AlertPlan::from(&AlertDialogRequest {
            id: DialogId(2),
            title: "Confirm".to_string(),
            message: "Delete?".to_string(),
            kind: AlertKind::Warning,
            buttons: vec!["Yes".to_string(), "No".to_string()],
        });
        assert_eq!(yes_no.flags, MB_ICONWARNING | MB_YESNO);
        assert_eq!(
            Win32AlertResult::from((&yes_no, IDNO)).0,
            AlertDialogOutcome {
                button_index: Some(1),
                cancelled: false,
                error: None,
            }
        );
        assert!(Win32AlertResult::from((&yes_no, IDCANCEL)).0.cancelled);
        assert!(Win32AlertResult::from((&yes_no, 0)).0.error.is_some());
    }
}
