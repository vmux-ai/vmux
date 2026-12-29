use std::ffi::OsStr;
use std::io::{self, ErrorKind};
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;
pub(crate) const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
pub(crate) const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
pub(crate) const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
pub(crate) const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x0000_0010;
pub(crate) const FILE_SHARE_ALL: u32 = 0x0000_0007;
#[cfg(target_os = "windows")]
pub(crate) const FILE_NAME_NORMALIZED: u32 = 0x0000_0000;

const DEFAULT_PATHEXT: &[&str] = &[".EXE", ".CMD", ".BAT", ".COM"];

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FileTime {
    pub(crate) _low_date_time: u32,
    pub(crate) _high_date_time: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ByHandleFileInformation {
    pub(crate) _file_attributes: u32,
    pub(crate) _creation_time: FileTime,
    pub(crate) _last_access_time: FileTime,
    pub(crate) _last_write_time: FileTime,
    pub(crate) volume_serial_number: u32,
    pub(crate) _file_size_high: u32,
    pub(crate) _file_size_low: u32,
    pub(crate) _number_of_links: u32,
    pub(crate) file_index_high: u32,
    pub(crate) file_index_low: u32,
}

#[derive(Clone, Copy, Debug, Eq)]
pub(crate) struct Win32HandleIdentity {
    pub(crate) volume_serial: u32,
    pub(crate) file_index: u64,
}

impl PartialEq for Win32HandleIdentity {
    fn eq(&self, other: &Self) -> bool {
        self.volume_serial == other.volume_serial && self.file_index == other.file_index
    }
}

impl From<&ByHandleFileInformation> for Win32HandleIdentity {
    fn from(info: &ByHandleFileInformation) -> Self {
        let file_index = (u64::from(info.file_index_high) << 32) | u64::from(info.file_index_low);
        Self {
            volume_serial: info.volume_serial_number,
            file_index,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Win32PathExtList {
    extensions: Vec<String>,
}

impl Win32PathExtList {
    pub(crate) fn from_env_value(raw: Option<&str>) -> Self {
        let mut extensions = Vec::new();
        if let Some(raw) = raw {
            for item in raw.split(';') {
                let trimmed = item.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let normalized = if trimmed.starts_with('.') {
                    trimmed.to_ascii_uppercase()
                } else {
                    format!(".{}", trimmed.to_ascii_uppercase())
                };
                if !extensions.contains(&normalized) {
                    extensions.push(normalized);
                }
            }
        }
        if extensions.is_empty() {
            extensions = DEFAULT_PATHEXT
                .iter()
                .map(|ext| (*ext).to_owned())
                .collect();
        }
        Self { extensions }
    }

    #[cfg(test)]
    pub(crate) fn has_known_extension(&self, program: &str) -> bool {
        let base = program.rsplit(['/', '\\']).next().unwrap_or(program);
        let Some((_, ext)) = base.rsplit_once('.') else {
            return false;
        };
        let dotted = format!(".{}", ext.to_ascii_uppercase());
        self.extensions.iter().any(|known| known == &dotted)
    }

    pub(crate) fn candidates(&self, directory: &Path, command: &str) -> Vec<PathBuf> {
        let base = command.rsplit(['/', '\\']).next().unwrap_or(command);
        let has_known = base.rsplit_once('.').is_some_and(|(_, ext)| {
            let dotted = format!(".{}", ext.to_ascii_uppercase());
            self.extensions.iter().any(|known| known == &dotted)
        });
        if has_known {
            return vec![directory.join(command)];
        }
        self.extensions
            .iter()
            .map(|ext| directory.join(format!("{command}{ext}")))
            .collect()
    }

    pub(crate) fn explicit_candidates(&self, program: &str) -> Vec<PathBuf> {
        let base = program.rsplit(['/', '\\']).next().unwrap_or(program);
        let has_known = base.rsplit_once('.').is_some_and(|(_, ext)| {
            let dotted = format!(".{}", ext.to_ascii_uppercase());
            self.extensions.iter().any(|known| known == &dotted)
        });
        if has_known {
            return vec![PathBuf::from(program)];
        }
        let mut results = vec![PathBuf::from(program)];
        for ext in &self.extensions {
            results.push(PathBuf::from(format!("{program}{ext}")));
        }
        results
    }

    #[cfg(test)]
    pub(crate) fn extensions(&self) -> &[String] {
        &self.extensions
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Win32ToolInvocation {
    pub(crate) program: PathBuf,
    pub(crate) args: Vec<String>,
    pub(crate) raw_cmd_line: Option<String>,
    pub(crate) creation_flags: u32,
}

impl Win32ToolInvocation {
    pub(crate) fn plan(program: &Path, arguments: &[String]) -> Self {
        let is_batch = program
            .extension()
            .and_then(OsStr::to_str)
            .is_some_and(|ext| ext.eq_ignore_ascii_case("cmd") || ext.eq_ignore_ascii_case("bat"));
        if !is_batch {
            return Self {
                program: program.to_path_buf(),
                args: arguments.to_vec(),
                raw_cmd_line: None,
                creation_flags: CREATE_NO_WINDOW,
            };
        }
        let mut parts = Vec::with_capacity(arguments.len() + 1);
        parts.push(format!("\"{}\"", program.to_string_lossy()));
        for arg in arguments {
            let quoted = if arg.is_empty() {
                "\"\"".to_owned()
            } else {
                let needs_quoting = arg.bytes().any(|byte| {
                    matches!(
                        byte,
                        b' ' | b'\t'
                            | b'"'
                            | b'&'
                            | b'|'
                            | b'<'
                            | b'>'
                            | b'('
                            | b')'
                            | b'^'
                            | b'%'
                            | b'!'
                            | b'='
                            | b';'
                            | b','
                    )
                });
                if !needs_quoting {
                    arg.to_owned()
                } else {
                    let escaped = arg.replace('"', "\\\"").replace('%', "\"^%\"");
                    format!("\"{escaped}\"")
                }
            };
            parts.push(quoted);
        }
        Self {
            program: PathBuf::from("cmd.exe"),
            args: vec!["/d".into(), "/s".into(), "/c".into()],
            raw_cmd_line: Some(format!("\"{}\"", parts.join(" "))),
            creation_flags: CREATE_NO_WINDOW,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Win32DirectoryFlags {
    pub(crate) scoped: bool,
}

impl Win32DirectoryFlags {
    pub(crate) const fn open_flags(&self) -> u32 {
        if self.scoped {
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT
        } else {
            FILE_FLAG_BACKUP_SEMANTICS
        }
    }

    pub(crate) const fn accepts_attributes(&self, attributes: u32) -> bool {
        if attributes & FILE_ATTRIBUTE_DIRECTORY == 0 {
            return false;
        }
        if self.scoped && (attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0) {
            return false;
        }
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Win32PathHelper<'a>(&'a str);

impl<'a> Win32PathHelper<'a> {
    pub(crate) const fn new(raw: &'a str) -> Self {
        Self(raw)
    }

    pub(crate) fn strip_extended_prefix(self) -> PathBuf {
        if let Some(rest) = self.0.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{rest}"));
        }
        if let Some(rest) = self.0.strip_prefix(r"\\?\") {
            return PathBuf::from(rest);
        }
        PathBuf::from(self.0)
    }

    pub(crate) fn validate_entry_name(name: &OsStr) -> io::Result<()> {
        if name.is_empty() {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "directory entry name must not be empty",
            ));
        }
        if let Some(text) = name.to_str()
            && text.contains(['/', '\\', ':', '\0'])
        {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "directory entry name must be a single path component",
            ));
        }
        let mut components = Path::new(name).components();
        match (components.next(), components.next()) {
            (Some(Component::Normal(_)), None) => Ok(()),
            _ => Err(io::Error::new(
                ErrorKind::InvalidInput,
                "directory entry name must be a single path component",
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::mem::size_of;

    use super::*;

    #[test]
    fn pathext_list_normalizes_and_generates_candidates() {
        let defaults = Win32PathExtList::from_env_value(None);
        assert_eq!(defaults.extensions(), &[".EXE", ".CMD", ".BAT", ".COM"]);

        let custom = Win32PathExtList::from_env_value(Some(" .exe ; cmd; .EXE ; .ps1 ; "));
        assert_eq!(custom.extensions(), &[".EXE", ".CMD", ".PS1"]);

        assert!(custom.has_known_extension("npm.cmd"));
        assert!(custom.has_known_extension(r"C:\tools\node.EXE"));
        assert!(!custom.has_known_extension("npm"));

        let dir = Path::new(r"C:\Program Files\nodejs");
        let candidates = custom.candidates(dir, "npm");
        assert_eq!(
            candidates,
            vec![
                dir.join("npm.EXE"),
                dir.join("npm.CMD"),
                dir.join("npm.PS1"),
            ]
        );
        assert_eq!(custom.candidates(dir, "npm.cmd"), vec![dir.join("npm.cmd")]);

        let explicit = defaults.explicit_candidates(r"C:\tools\vibe");
        assert_eq!(explicit.len(), 5);
        assert_eq!(explicit[0], PathBuf::from(r"C:\tools\vibe"));
        assert_eq!(explicit[1], PathBuf::from(r"C:\tools\vibe.EXE"));
    }

    #[test]
    fn tool_invocation_wraps_batch_scripts_and_sets_create_no_window() {
        let exe_plan = Win32ToolInvocation::plan(
            Path::new(r"C:\tools\rg.exe"),
            &["--files".into(), "src".into()],
        );
        assert_eq!(exe_plan.program, PathBuf::from(r"C:\tools\rg.exe"));
        assert_eq!(exe_plan.args, vec!["--files", "src"]);
        assert!(exe_plan.raw_cmd_line.is_none());
        assert_eq!(exe_plan.creation_flags, CREATE_NO_WINDOW);
        assert_eq!(CREATE_NO_WINDOW, 0x0800_0000);

        let batch_plan = Win32ToolInvocation::plan(
            Path::new(r"C:\Program Files\nodejs\npm.cmd"),
            &[
                "install".into(),
                "".into(),
                "a&b".into(),
                "%TEMP%".into(),
                "plain".into(),
            ],
        );
        assert_eq!(batch_plan.program, PathBuf::from("cmd.exe"));
        assert_eq!(batch_plan.args, vec!["/d", "/s", "/c"]);
        assert_eq!(batch_plan.creation_flags, CREATE_NO_WINDOW);
        assert_eq!(
            batch_plan.raw_cmd_line.as_deref(),
            Some(r#"""C:\Program Files\nodejs\npm.cmd" install "" "a&b" ""^%"TEMP"^%"" plain""#)
        );
    }

    #[test]
    fn directory_flags_extended_prefixes_entry_names_and_handle_identity() {
        assert_eq!(size_of::<FileTime>(), 8);
        assert_eq!(size_of::<ByHandleFileInformation>(), 52);
        assert_eq!(FILE_FLAG_OPEN_REPARSE_POINT, 0x0020_0000);
        assert_eq!(FILE_FLAG_BACKUP_SEMANTICS, 0x0200_0000);
        assert_eq!(FILE_SHARE_ALL, 0x0000_0007);

        let scoped = Win32DirectoryFlags { scoped: true };
        assert_eq!(
            scoped.open_flags(),
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT
        );
        assert!(scoped.accepts_attributes(FILE_ATTRIBUTE_DIRECTORY));
        assert!(
            !scoped.accepts_attributes(FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT)
        );
        assert!(!scoped.accepts_attributes(0x0000_0080));

        let unscoped = Win32DirectoryFlags { scoped: false };
        assert_eq!(unscoped.open_flags(), FILE_FLAG_BACKUP_SEMANTICS);
        assert!(
            unscoped.accepts_attributes(FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT)
        );

        assert_eq!(
            Win32PathHelper::new(r"\\?\C:\Users\dev\tool").strip_extended_prefix(),
            PathBuf::from(r"C:\Users\dev\tool")
        );
        assert_eq!(
            Win32PathHelper::new(r"\\?\UNC\server\share\dir").strip_extended_prefix(),
            PathBuf::from(r"\\server\share\dir")
        );

        assert!(Win32PathHelper::validate_entry_name(OsStr::new("valid-dir")).is_ok());
        for bad in ["", ".", "..", "a/b", r"a\b", "C:foo", "a\0b"] {
            assert!(
                Win32PathHelper::validate_entry_name(OsStr::new(bad)).is_err(),
                "expected rejection for {bad:?}"
            );
        }

        let info = ByHandleFileInformation {
            volume_serial_number: 7,
            file_index_high: 2,
            file_index_low: 9,
            ..Default::default()
        };
        let id = Win32HandleIdentity::from(&info);
        assert_eq!(id.volume_serial, 7);
        assert_eq!(id.file_index, (2u64 << 32) | 9u64);
    }
}
