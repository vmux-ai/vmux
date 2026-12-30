use std::error::Error;
use std::fmt;
use std::path::{Path, PathBuf};

use vmux_path::WindowsPath;
use vmux_profile::{GIT_HASH, Product};

pub(super) const DETACHED_PROCESS: u32 = 0x0000_0008;
pub(super) const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
pub(super) const CREATE_NO_WINDOW: u32 = 0x0800_0000;
pub(super) const DETACHED_CREATION_FLAGS: u32 =
    CREATE_NEW_PROCESS_GROUP | DETACHED_PROCESS | CREATE_NO_WINDOW;
pub(super) const RUN_REGISTRY_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum StartupSpecError {
    InvalidValueName,
    EmptyBinaryPath,
    RelativeBinaryPath,
    ControlCharacter,
}

impl fmt::Display for StartupSpecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidValueName => f.write_str("invalid Windows Startup registry value name"),
            Self::EmptyBinaryPath => f.write_str("service binary path must not be empty"),
            Self::RelativeBinaryPath => f.write_str("service binary path must be absolute"),
            Self::ControlCharacter => {
                f.write_str("Windows startup entry must not contain control characters")
            }
        }
    }
}

impl Error for StartupSpecError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct WindowsStartupSpec {
    pub(super) value_name: String,
    pub(super) binary: PathBuf,
    pub(super) args: Vec<String>,
    pub(super) profile: String,
}

impl From<(&str, &Path)> for WindowsStartupSpec {
    fn from((profile, binary): (&str, &Path)) -> Self {
        let value_name = match profile {
            "release" => Product::service_name().to_string(),
            "local" => format!("{} ({GIT_HASH})", Product::service_name()),
            other => format!("{} ({other})", Product::service_name()),
        };
        Self {
            value_name,
            binary: binary.to_path_buf(),
            args: Vec::new(),
            profile: profile.to_string(),
        }
    }
}

impl<F> From<(&str, &Path, F)> for WindowsStartupSpec
where
    F: Fn(&Path) -> bool,
{
    fn from((profile, binary, exists): (&str, &Path, F)) -> Self {
        let resolved = if exists(binary) {
            binary.to_path_buf()
        } else {
            let with_exe = PathBuf::from(format!("{}.exe", binary.to_string_lossy()));
            if exists(&with_exe) {
                with_exe
            } else {
                let mut found = None;
                if let Some(dir) = binary.parent() {
                    let candidates = [
                        dir.join(format!("{}.exe", Product::service_name())),
                        dir.join("vmux_service.exe"),
                    ];
                    for candidate in candidates {
                        if exists(&candidate) {
                            found = Some(candidate);
                            break;
                        }
                    }
                }
                found.unwrap_or_else(|| binary.to_path_buf())
            }
        };
        Self::from((profile, resolved.as_path()))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct WindowsRunKeyEntry {
    pub(super) key_path: String,
    pub(super) value_name: String,
    pub(super) command_line: String,
}

impl TryFrom<&str> for WindowsRunKeyEntry {
    type Error = StartupSpecError;

    fn try_from(value_name: &str) -> Result<Self, Self::Error> {
        if value_name.is_empty()
            || value_name.len() > 255
            || value_name
                .chars()
                .any(|ch| ch.is_control() || matches!(ch, '\\' | '/'))
        {
            return Err(StartupSpecError::InvalidValueName);
        }
        Ok(Self {
            key_path: RUN_REGISTRY_KEY.to_string(),
            value_name: value_name.to_string(),
            command_line: String::new(),
        })
    }
}

impl TryFrom<&WindowsStartupSpec> for WindowsRunKeyEntry {
    type Error = StartupSpecError;

    fn try_from(spec: &WindowsStartupSpec) -> Result<Self, Self::Error> {
        let mut entry = Self::try_from(spec.value_name.as_str())?;
        if spec.binary.as_os_str().is_empty() {
            return Err(StartupSpecError::EmptyBinaryPath);
        }
        let binary_str = spec.binary.to_string_lossy();
        if binary_str.chars().any(char::is_control) {
            return Err(StartupSpecError::ControlCharacter);
        }
        if !WindowsPath::new(&binary_str).is_windows_absolute() {
            return Err(StartupSpecError::RelativeBinaryPath);
        }
        let quote = |value: &str| -> Result<String, StartupSpecError> {
            if value.chars().any(char::is_control) {
                return Err(StartupSpecError::ControlCharacter);
            }
            let needs_quotes =
                value.is_empty() || value.chars().any(|ch| matches!(ch, ' ' | '\t' | '"'));
            if !needs_quotes {
                return Ok(value.to_string());
            }
            let mut out = String::with_capacity(value.len() + 2);
            out.push('"');
            let mut backslashes = 0usize;
            for ch in value.chars() {
                match ch {
                    '\\' => backslashes += 1,
                    '"' => {
                        for _ in 0..(backslashes * 2 + 1) {
                            out.push('\\');
                        }
                        out.push('"');
                        backslashes = 0;
                    }
                    other => {
                        for _ in 0..backslashes {
                            out.push('\\');
                        }
                        backslashes = 0;
                        out.push(other);
                    }
                }
            }
            for _ in 0..(backslashes * 2) {
                out.push('\\');
            }
            out.push('"');
            Ok(out)
        };
        let mut parts = Vec::with_capacity(1 + spec.args.len());
        parts.push(quote(&binary_str)?);
        for arg in &spec.args {
            parts.push(quote(arg)?);
        }
        entry.command_line = parts.join(" ");
        Ok(entry)
    }
}

impl From<&WindowsRunKeyEntry> for Vec<String> {
    fn from(entry: &WindowsRunKeyEntry) -> Self {
        if entry.command_line.is_empty() {
            return vec![
                "delete".to_string(),
                entry.key_path.clone(),
                "/v".to_string(),
                entry.value_name.clone(),
                "/f".to_string(),
            ];
        }
        vec![
            "add".to_string(),
            entry.key_path.clone(),
            "/v".to_string(),
            entry.value_name.clone(),
            "/t".to_string(),
            "REG_SZ".to_string(),
            "/d".to_string(),
            entry.command_line.clone(),
            "/f".to_string(),
        ]
    }
}

impl From<&WindowsRunKeyEntry> for PathBuf {
    fn from(entry: &WindowsRunKeyEntry) -> Self {
        Self::from(format!(r"{}\{}", entry.key_path, entry.value_name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detached_creation_flags_combine_group_detached_and_no_window() {
        assert_eq!(DETACHED_CREATION_FLAGS, 0x0800_0208);
        assert_ne!(DETACHED_CREATION_FLAGS & CREATE_NEW_PROCESS_GROUP, 0);
        assert_ne!(DETACHED_CREATION_FLAGS & DETACHED_PROCESS, 0);
        assert_ne!(DETACHED_CREATION_FLAGS & CREATE_NO_WINDOW, 0);
    }

    #[test]
    fn value_names_and_run_key_entry_match_profiles_and_quote_paths() {
        assert_eq!(
            WindowsStartupSpec::from(("release", Path::new(""))).value_name,
            Product::service_name()
        );
        assert_eq!(
            WindowsStartupSpec::from(("dev", Path::new(""))).value_name,
            format!("{} (dev)", Product::service_name())
        );
        let local_name = WindowsStartupSpec::from(("local", Path::new(""))).value_name;
        assert!(local_name.starts_with(Product::service_name()));
        assert_ne!(local_name, format!("{} (local)", Product::service_name()));

        let mut spec = WindowsStartupSpec::from((
            "release",
            Path::new(r"C:\Program Files\Vmux\Vmux Service.exe"),
        ));
        spec.args = vec![
            "--profile".to_string(),
            "my \"dev\" dir\\".to_string(),
            "".to_string(),
        ];
        let entry = WindowsRunKeyEntry::try_from(&spec).expect("valid startup entry");
        assert_eq!(entry.key_path, RUN_REGISTRY_KEY);
        assert_eq!(entry.value_name, Product::service_name());
        assert_eq!(
            entry.command_line,
            r#""C:\Program Files\Vmux\Vmux Service.exe" --profile "my \"dev\" dir\\" """#
        );

        let add_args = Vec::<String>::from(&entry);
        assert_eq!(
            add_args,
            vec![
                "add",
                RUN_REGISTRY_KEY,
                "/v",
                Product::service_name(),
                "/t",
                "REG_SZ",
                "/d",
                entry.command_line.as_str(),
                "/f",
            ]
        );
        let delete_entry = WindowsRunKeyEntry::try_from(entry.value_name.as_str()).unwrap();
        assert_eq!(
            Vec::<String>::from(&delete_entry),
            vec![
                "delete",
                RUN_REGISTRY_KEY,
                "/v",
                Product::service_name(),
                "/f",
            ]
        );
        assert_eq!(
            PathBuf::from(&entry),
            PathBuf::from(format!(r"{RUN_REGISTRY_KEY}\{}", Product::service_name()))
        );
    }

    #[test]
    fn resolves_windows_service_binary_candidates_with_exe_suffix() {
        let dir = Path::new(r"C:\Program Files\Vmux");
        let missing_ext = dir.join("vmux_service");
        let resolved_direct =
            WindowsStartupSpec::from(("release", missing_ext.as_path(), |p: &Path| {
                p == dir.join("vmux_service.exe")
            }))
            .binary;
        assert_eq!(resolved_direct, dir.join("vmux_service.exe"));

        let resolved_named =
            WindowsStartupSpec::from(("release", missing_ext.as_path(), |p: &Path| {
                p == dir.join(format!("{}.exe", Product::service_name()))
            }))
            .binary;
        assert_eq!(
            resolved_named,
            dir.join(format!("{}.exe", Product::service_name()))
        );
    }

    #[test]
    fn rejects_relative_empty_and_control_char_startup_specs() {
        let base = WindowsStartupSpec::from(("dev", Path::new(r"C:\Vmux\vmux_service.exe")));

        let mut bad = base.clone();
        bad.value_name = r"bad\name".to_string();
        assert_eq!(
            WindowsRunKeyEntry::try_from(&bad),
            Err(StartupSpecError::InvalidValueName)
        );

        let mut bad = base.clone();
        bad.binary = PathBuf::new();
        assert_eq!(
            WindowsRunKeyEntry::try_from(&bad),
            Err(StartupSpecError::EmptyBinaryPath)
        );

        let mut bad = base.clone();
        bad.binary = PathBuf::from(r"relative\vmux_service.exe");
        assert_eq!(
            WindowsRunKeyEntry::try_from(&bad),
            Err(StartupSpecError::RelativeBinaryPath)
        );

        let mut bad = base.clone();
        bad.args = vec!["bad\narg".to_string()];
        assert_eq!(
            WindowsRunKeyEntry::try_from(&bad),
            Err(StartupSpecError::ControlCharacter)
        );

        assert_eq!(
            WindowsRunKeyEntry::try_from(""),
            Err(StartupSpecError::InvalidValueName)
        );
    }
}
