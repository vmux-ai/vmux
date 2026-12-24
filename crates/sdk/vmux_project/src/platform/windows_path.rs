use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[cfg(test)]
pub(crate) const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x0000_0010;
pub(crate) const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
#[cfg(target_os = "windows")]
pub(crate) const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
#[cfg(target_os = "windows")]
pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(target_os = "windows")]
pub(crate) const ERROR_PRIVILEGE_NOT_HELD: i32 = 1314;
#[cfg(test)]
pub(crate) const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;
#[cfg(test)]
pub(crate) const IO_REPARSE_TAG_SYMLINK: u32 = 0xA000_000C;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) enum WindowsPathScope {
    Drive,
    Unc,
    Relative,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct WindowsNormalizedPath {
    pub(crate) display: String,
    pub(crate) comparison_key: String,
    pub(crate) scope: WindowsPathScope,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct ReservedSegmentCheck(bool);

impl From<&str> for ReservedSegmentCheck {
    fn from(segment: &str) -> Self {
        if segment.is_empty()
            || segment.ends_with('.')
            || segment.ends_with(' ')
            || segment
                .chars()
                .any(|ch| ch.is_control() || matches!(ch, '<' | '>' | ':' | '"' | '|' | '?' | '*'))
        {
            return Self(true);
        }
        let stem = segment.split('.').next().unwrap_or_default().trim_end();
        let reserved = matches!(
            stem.to_ascii_uppercase().as_str(),
            "CON"
                | "PRN"
                | "AUX"
                | "NUL"
                | "COM1"
                | "COM2"
                | "COM3"
                | "COM4"
                | "COM5"
                | "COM6"
                | "COM7"
                | "COM8"
                | "COM9"
                | "LPT1"
                | "LPT2"
                | "LPT3"
                | "LPT4"
                | "LPT5"
                | "LPT6"
                | "LPT7"
                | "LPT8"
                | "LPT9"
        );
        Self(reserved)
    }
}

impl TryFrom<&str> for WindowsNormalizedPath {
    type Error = String;

    fn try_from(raw: &str) -> Result<Self, Self::Error> {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.contains('\0') {
            return Err("path must not be empty or contain NUL bytes".to_string());
        }
        let stripped = if let Some(rest) = trimmed.strip_prefix(r"\\?\UNC\") {
            format!(r"\\{rest}")
        } else if let Some(rest) = trimmed.strip_prefix(r"\\?\unc\") {
            format!(r"\\{rest}")
        } else if let Some(rest) = trimmed.strip_prefix(r"\\?\") {
            rest.to_string()
        } else {
            trimmed.to_string()
        };
        let bytes = stripped.as_bytes();
        let (scope, prefix, rest, rooted) = if let Some(unc_body) = stripped
            .strip_prefix(r"\\")
            .or_else(|| stripped.strip_prefix("//"))
        {
            if unc_body.starts_with(['?', '.', '\\', '/']) {
                return Err("device namespace path is not allowed".to_string());
            }
            let Some((server, after_server)) = unc_body.split_once(['\\', '/']) else {
                return Err("UNC path is missing share name".to_string());
            };
            if server.is_empty() || ReservedSegmentCheck::from(server).0 {
                return Err("UNC server name is invalid".to_string());
            }
            let (share, tail) = after_server
                .split_once(['\\', '/'])
                .unwrap_or((after_server, ""));
            if share.is_empty() || ReservedSegmentCheck::from(share).0 {
                return Err("UNC share name is invalid".to_string());
            }
            (
                WindowsPathScope::Unc,
                format!(r"\\{server}\{share}"),
                tail,
                true,
            )
        } else if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            let drive = (bytes[0] as char).to_ascii_uppercase();
            let after = stripped.get(2..).unwrap_or_default();
            let Some(tail) = after.strip_prefix(['\\', '/']) else {
                return Err("drive-relative Windows path is not supported".to_string());
            };
            (WindowsPathScope::Drive, format!(r"{drive}:\"), tail, true)
        } else {
            (
                WindowsPathScope::Relative,
                String::new(),
                stripped.as_str(),
                false,
            )
        };

        let mut stack: Vec<&str> = Vec::new();
        for segment in rest.split(['\\', '/']) {
            match segment {
                "" | "." => {}
                ".." => match stack.last().copied() {
                    Some(prev) if prev != ".." => {
                        stack.pop();
                    }
                    _ if !rooted => stack.push(".."),
                    _ => {}
                },
                other => {
                    if ReservedSegmentCheck::from(other).0 {
                        return Err(format!("invalid Windows path component `{other}`"));
                    }
                    stack.push(other);
                }
            }
        }
        let body = stack.join(r"\");
        let display = if prefix.is_empty() {
            body
        } else if body.is_empty() {
            prefix
        } else if prefix.ends_with('\\') {
            format!("{prefix}{body}")
        } else {
            format!(r"{prefix}\{body}")
        };
        let comparison_key = display.to_ascii_lowercase();
        Ok(Self {
            display,
            comparison_key,
            scope,
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct WindowsRootMatch(pub(crate) bool);

impl From<(&str, &str)> for WindowsRootMatch {
    fn from((left, right): (&str, &str)) -> Self {
        let Ok(lhs) = WindowsNormalizedPath::try_from(left) else {
            return Self(left.eq_ignore_ascii_case(right));
        };
        let Ok(rhs) = WindowsNormalizedPath::try_from(right) else {
            return Self(left.eq_ignore_ascii_case(right));
        };
        Self(lhs.scope == rhs.scope && lhs.comparison_key == rhs.comparison_key)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct WindowsRootStrip(pub(crate) Option<PathBuf>);

impl From<(&str, &str)> for WindowsRootStrip {
    fn from((root, candidate): (&str, &str)) -> Self {
        let Ok(norm_root) = WindowsNormalizedPath::try_from(root) else {
            return Self(None);
        };
        let Ok(norm_candidate) = WindowsNormalizedPath::try_from(candidate) else {
            return Self(None);
        };
        if norm_root.scope != norm_candidate.scope {
            return Self(None);
        }
        if norm_root.comparison_key == norm_candidate.comparison_key {
            return Self(Some(PathBuf::new()));
        }
        let root_key = norm_root.comparison_key.trim_end_matches('\\');
        let Some(rest) = norm_candidate.comparison_key.strip_prefix(root_key) else {
            return Self(None);
        };
        if !rest.starts_with('\\') {
            return Self(None);
        }
        let offset = root_key.len() + 1;
        let Some(tail) = norm_candidate.display.get(offset..) else {
            return Self(None);
        };
        let mut relative = PathBuf::new();
        for segment in tail.split('\\').filter(|part| !part.is_empty()) {
            relative.push(segment);
        }
        Self(Some(relative))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct WindowsReparseAttributes {
    pub(crate) file_attributes: u32,
    pub(crate) reparse_tag: Option<u32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct WindowsReparseStatus {
    pub(crate) is_reparse_point: bool,
    #[cfg(test)]
    pub(crate) is_directory: bool,
    #[cfg(test)]
    pub(crate) is_symlink: bool,
    #[cfg(test)]
    pub(crate) is_junction: bool,
}

impl From<WindowsReparseAttributes> for WindowsReparseStatus {
    fn from(attrs: WindowsReparseAttributes) -> Self {
        let is_reparse_point = (attrs.file_attributes & FILE_ATTRIBUTE_REPARSE_POINT) != 0;
        #[cfg(not(test))]
        let _ = attrs.reparse_tag;
        Self {
            is_reparse_point,
            #[cfg(test)]
            is_directory: (attrs.file_attributes & FILE_ATTRIBUTE_DIRECTORY) != 0,
            #[cfg(test)]
            is_symlink: is_reparse_point && attrs.reparse_tag == Some(IO_REPARSE_TAG_SYMLINK),
            #[cfg(test)]
            is_junction: is_reparse_point && attrs.reparse_tag == Some(IO_REPARSE_TAG_MOUNT_POINT),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct WindowsJunctionArgs(pub(crate) Vec<String>);

impl TryFrom<(&str, &str)> for WindowsJunctionArgs {
    type Error = String;

    fn try_from((original, link): (&str, &str)) -> Result<Self, Self::Error> {
        let target = WindowsNormalizedPath::try_from(original)?;
        let mount = WindowsNormalizedPath::try_from(link)?;
        if target.scope != WindowsPathScope::Drive || mount.scope != WindowsPathScope::Drive {
            return Err(
                "Windows directory junctions require absolute local drive paths".to_string(),
            );
        }
        if target.display.contains(['"', '\r', '\n']) || mount.display.contains(['"', '\r', '\n']) {
            return Err("junction path contains unsafe shell characters".to_string());
        }
        Ok(Self(vec![
            "/d".to_string(),
            "/s".to_string(),
            "/c".to_string(),
            "mklink".to_string(),
            "/J".to_string(),
            mount.display,
            target.display,
        ]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_drive_and_unc_and_extended_length_paths() {
        let drive = WindowsNormalizedPath::try_from(r"\\?\c:\Users\Alice\..\Bob\Projects").unwrap();
        assert_eq!(drive.scope, WindowsPathScope::Drive);
        assert_eq!(drive.display, r"C:\Users\Bob\Projects");
        assert_eq!(drive.comparison_key, r"c:\users\bob\projects");

        let unc = WindowsNormalizedPath::try_from(r"\\?\UNC\FileSrv\TeamShare\repos\vmux").unwrap();
        assert_eq!(unc.scope, WindowsPathScope::Unc);
        assert_eq!(unc.display, r"\\FileSrv\TeamShare\repos\vmux");
        assert_eq!(unc.comparison_key, r"\\filesrv\teamshare\repos\vmux");
    }

    #[test]
    fn rejects_reserved_device_names_nul_and_device_namespaces() {
        assert!(WindowsNormalizedPath::try_from(r"C:\Projects\CON").is_err());
        assert!(WindowsNormalizedPath::try_from(r"C:\Projects\nul.txt").is_err());
        assert!(WindowsNormalizedPath::try_from(r"C:\Projects\COM1").is_err());
        assert!(WindowsNormalizedPath::try_from(r"\\.\pipe\docker_engine").is_err());
        assert!(WindowsNormalizedPath::try_from("C:\\Projects\\bad\0name").is_err());
        assert!(WindowsNormalizedPath::try_from("C:relative\\path").is_err());
    }

    #[test]
    fn root_matching_and_prefix_stripping_are_case_insensitive_and_boundary_safe() {
        assert!(WindowsRootMatch::from((r"C:\Users\Dev\Projects", r"\\?\c:\users\dev\projects")).0);
        assert!(
            WindowsRootMatch::from((
                r"\\Server\Share\Workspaces",
                r"\\?\UNC\server\share\workspaces"
            ))
            .0
        );
        assert!(!WindowsRootMatch::from((r"C:\Projects", r"C:\Projects2")).0);

        let stripped = WindowsRootStrip::from((
            r"C:\Users\Dev\Projects",
            r"\\?\c:\users\dev\projects\Org\App",
        ))
        .0
        .unwrap();
        assert_eq!(stripped, PathBuf::from("Org").join("App"));

        let same = WindowsRootStrip::from((r"C:\Projects", r"c:\projects"))
            .0
            .unwrap();
        assert_eq!(same, PathBuf::new());

        assert!(
            WindowsRootStrip::from((r"C:\Projects", r"C:\Projects2\App"))
                .0
                .is_none()
        );
        assert!(
            WindowsRootStrip::from((
                r"\\Server\Share\Projects",
                r"\\?\UNC\server\share\projects\Team\Repo"
            ))
            .0
            .is_some()
        );
    }

    #[test]
    fn reparse_attributes_distinguish_regular_symlink_and_junction() {
        let regular = WindowsReparseStatus::from(WindowsReparseAttributes {
            file_attributes: 0x0000_0080,
            reparse_tag: None,
        });
        assert!(!regular.is_reparse_point && !regular.is_symlink && !regular.is_junction);

        let symlink = WindowsReparseStatus::from(WindowsReparseAttributes {
            file_attributes: FILE_ATTRIBUTE_REPARSE_POINT,
            reparse_tag: Some(IO_REPARSE_TAG_SYMLINK),
        });
        assert!(symlink.is_reparse_point && symlink.is_symlink && !symlink.is_junction);

        let junction = WindowsReparseStatus::from(WindowsReparseAttributes {
            file_attributes: FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY,
            reparse_tag: Some(IO_REPARSE_TAG_MOUNT_POINT),
        });
        assert!(junction.is_reparse_point && junction.is_directory && junction.is_junction);
    }

    #[test]
    fn junction_plan_accepts_local_drive_paths_and_rejects_unc_or_reserved() {
        let args = WindowsJunctionArgs::try_from((
            r"\\?\c:\work\repo",
            r"C:\Users\Dev\.vmux\projects\imported\repo",
        ))
        .unwrap()
        .0;
        assert_eq!(
            args,
            vec![
                "/d",
                "/s",
                "/c",
                "mklink",
                "/J",
                r"C:\Users\Dev\.vmux\projects\imported\repo",
                r"C:\work\repo",
            ]
        );
        assert!(
            WindowsJunctionArgs::try_from((r"\\server\share\repo", r"C:\imported\repo")).is_err()
        );
        assert!(WindowsJunctionArgs::try_from((r"C:\work\CON", r"C:\imported\repo")).is_err());
    }
}
