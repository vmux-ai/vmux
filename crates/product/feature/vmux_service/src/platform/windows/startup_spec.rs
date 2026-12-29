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

impl WindowsStartupSpec {
    pub(super) fn for_profile(profile: &str, binary: &Path) -> Self {
        Self {
            value_name: Self::value_name_for_profile(profile),
            binary: binary.to_path_buf(),
            args: Vec::new(),
            profile: profile.to_string(),
        }
    }

    pub(super) fn value_name_for_profile(profile: &str) -> String {
        match profile {
            "release" => Product::service_name().to_string(),
            "local" => format!("{} ({GIT_HASH})", Product::service_name()),
            other => format!("{} ({other})", Product::service_name()),
        }
    }

    pub(super) fn binary_candidates(exe_dir: &Path) -> [PathBuf; 2] {
        [
            exe_dir.join(format!("{}.exe", Product::service_name())),
            exe_dir.join("vmux_service.exe"),
        ]
    }

    pub(super) fn resolve_binary(binary: &Path, exists: impl Fn(&Path) -> bool) -> PathBuf {
        if exists(binary) {
            return binary.to_path_buf();
        }
        let with_exe = PathBuf::from(format!("{}.exe", binary.to_string_lossy()));
        if exists(&with_exe) {
            return with_exe;
        }
        if let Some(dir) = binary.parent() {
            for candidate in Self::binary_candidates(dir) {
                if exists(&candidate) {
                    return candidate;
                }
            }
        }
        binary.to_path_buf()
    }

    fn validate_value_name(name: &str) -> Result<(), StartupSpecError> {
        if name.is_empty()
            || name.len() > 255
            || name
                .chars()
                .any(|ch| ch.is_control() || matches!(ch, '\\' | '/'))
        {
            return Err(StartupSpecError::InvalidValueName);
        }
        Ok(())
    }

    fn quote_command_arg(value: &str) -> Result<String, StartupSpecError> {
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
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct WindowsRunKeyEntry {
    pub(super) key_path: String,
    pub(super) value_name: String,
    pub(super) command_line: String,
}

impl WindowsRunKeyEntry {
    pub(super) fn reg_add_args(&self) -> Vec<String> {
        vec![
            "add".to_string(),
            self.key_path.clone(),
            "/v".to_string(),
            self.value_name.clone(),
            "/t".to_string(),
            "REG_SZ".to_string(),
            "/d".to_string(),
            self.command_line.clone(),
            "/f".to_string(),
        ]
    }

    pub(super) fn reg_delete_args_for(value_name: &str) -> Result<Vec<String>, StartupSpecError> {
        WindowsStartupSpec::validate_value_name(value_name)?;
        Ok(vec![
            "delete".to_string(),
            RUN_REGISTRY_KEY.to_string(),
            "/v".to_string(),
            value_name.to_string(),
            "/f".to_string(),
        ])
    }

    pub(super) fn display_target_for(value_name: &str) -> PathBuf {
        PathBuf::from(format!(r"{RUN_REGISTRY_KEY}\{value_name}"))
    }
}

impl TryFrom<&WindowsStartupSpec> for WindowsRunKeyEntry {
    type Error = StartupSpecError;

    fn try_from(spec: &WindowsStartupSpec) -> Result<Self, Self::Error> {
        WindowsStartupSpec::validate_value_name(&spec.value_name)?;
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
        let mut parts = Vec::with_capacity(1 + spec.args.len());
        parts.push(WindowsStartupSpec::quote_command_arg(&binary_str)?);
        for arg in &spec.args {
            parts.push(WindowsStartupSpec::quote_command_arg(arg)?);
        }
        Ok(Self {
            key_path: RUN_REGISTRY_KEY.to_string(),
            value_name: spec.value_name.clone(),
            command_line: parts.join(" "),
        })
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
            WindowsStartupSpec::value_name_for_profile("release"),
            Product::service_name()
        );
        assert_eq!(
            WindowsStartupSpec::value_name_for_profile("dev"),
            format!("{} (dev)", Product::service_name())
        );
        let local_name = WindowsStartupSpec::value_name_for_profile("local");
        assert!(local_name.starts_with(Product::service_name()));
        assert_ne!(local_name, format!("{} (local)", Product::service_name()));

        let mut spec = WindowsStartupSpec::for_profile(
            "release",
            Path::new(r"C:\Program Files\Vmux\Vmux Service.exe"),
        );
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

        let add_args = entry.reg_add_args();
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
        assert_eq!(
            WindowsRunKeyEntry::reg_delete_args_for(&entry.value_name).unwrap(),
            vec![
                "delete",
                RUN_REGISTRY_KEY,
                "/v",
                Product::service_name(),
                "/f",
            ]
        );
        assert_eq!(
            WindowsRunKeyEntry::display_target_for(&entry.value_name),
            PathBuf::from(format!(r"{RUN_REGISTRY_KEY}\{}", Product::service_name()))
        );
    }

    #[test]
    fn resolves_windows_service_binary_candidates_with_exe_suffix() {
        let dir = Path::new(r"C:\Program Files\Vmux");
        let candidates = WindowsStartupSpec::binary_candidates(dir);
        assert_eq!(
            candidates[0],
            dir.join(format!("{}.exe", Product::service_name()))
        );
        assert_eq!(candidates[1], dir.join("vmux_service.exe"));

        let missing_ext = dir.join("vmux_service");
        let resolved_direct =
            WindowsStartupSpec::resolve_binary(&missing_ext, |p| p == dir.join("vmux_service.exe"));
        assert_eq!(resolved_direct, dir.join("vmux_service.exe"));

        let resolved_named = WindowsStartupSpec::resolve_binary(&missing_ext, |p| {
            p == dir.join(format!("{}.exe", Product::service_name()))
        });
        assert_eq!(
            resolved_named,
            dir.join(format!("{}.exe", Product::service_name()))
        );
    }

    #[test]
    fn rejects_relative_empty_and_control_char_startup_specs() {
        let base = WindowsStartupSpec::for_profile("dev", Path::new(r"C:\Vmux\vmux_service.exe"));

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
            WindowsRunKeyEntry::reg_delete_args_for(""),
            Err(StartupSpecError::InvalidValueName)
        );
    }
}
