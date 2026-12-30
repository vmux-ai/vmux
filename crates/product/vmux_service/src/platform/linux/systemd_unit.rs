use std::error::Error;
use std::ffi::OsStr;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use vmux_profile::{GIT_HASH, Product};

use crate::storage::pairing::{ProcessServiceEnv, ServiceEnvConfig};
use crate::storage::service::{ServiceFs, ServiceWriteFn};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ServiceUnitError {
    InvalidUnitName,
    EmptyBinaryPath,
    RelativeBinaryPath,
    RelativeLogPath,
    ControlCharacter,
    InvalidEnvKey,
}

impl fmt::Display for ServiceUnitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUnitName => f.write_str("invalid systemd unit name"),
            Self::EmptyBinaryPath => f.write_str("service binary path must not be empty"),
            Self::RelativeBinaryPath => f.write_str("service binary path must be absolute"),
            Self::RelativeLogPath => f.write_str("service log path must be absolute"),
            Self::ControlCharacter => {
                f.write_str("systemd unit value must not contain control characters")
            }
            Self::InvalidEnvKey => f.write_str("invalid systemd environment variable name"),
        }
    }
}

impl Error for ServiceUnitError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ServiceUnitSpec {
    pub(super) unit_name: String,
    pub(super) description: String,
    pub(super) binary: PathBuf,
    pub(super) args: Vec<String>,
    pub(super) profile: String,
    pub(super) environment: Vec<(String, String)>,
    pub(super) log_path: PathBuf,
}

impl From<(&str, &Path, &Path)> for ServiceUnitSpec {
    fn from((profile, binary, log_path): (&str, &Path, &Path)) -> Self {
        let description = match profile {
            "release" => Product::service_name().to_string(),
            other => format!("{} ({other})", Product::service_name()),
        };
        let base = Product::config_name();
        let unit_name = match profile {
            "release" => format!("{base}-service.service"),
            "local" => format!("{base}-service-{GIT_HASH}.service"),
            other => format!("{base}-service-{other}.service"),
        };
        Self {
            unit_name,
            description,
            binary: binary.to_path_buf(),
            args: Vec::new(),
            profile: profile.to_string(),
            environment: Vec::new(),
            log_path: log_path.to_path_buf(),
        }
    }
}

struct ValidatedUnitName;

impl TryFrom<&str> for ValidatedUnitName {
    type Error = ServiceUnitError;

    fn try_from(name: &str) -> Result<Self, Self::Error> {
        let Some(stem) = name.strip_suffix(".service") else {
            return Err(ServiceUnitError::InvalidUnitName);
        };
        if stem.is_empty()
            || !stem.bytes().all(|byte| {
                byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'@' | b':')
            })
        {
            return Err(ServiceUnitError::InvalidUnitName);
        }
        Ok(Self)
    }
}

struct DirectiveValue(String);

impl TryFrom<&str> for DirectiveValue {
    type Error = ServiceUnitError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        if value.chars().any(|ch| matches!(ch, '\0' | '\n' | '\r')) {
            return Err(ServiceUnitError::ControlCharacter);
        }
        Ok(Self(value.replace('%', "%%")))
    }
}

struct ExecArg(String);

impl TryFrom<&str> for ExecArg {
    type Error = ServiceUnitError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        if value.chars().any(|ch| matches!(ch, '\0' | '\n' | '\r')) {
            return Err(ServiceUnitError::ControlCharacter);
        }
        let needs_quotes = value.is_empty()
            || value.chars().any(|ch| {
                ch.is_ascii_whitespace() || matches!(ch, '"' | '\'' | '\\' | ';' | '$' | '%')
            });
        let mut out = String::with_capacity(value.len() + 2);
        if needs_quotes {
            out.push('"');
        }
        for ch in value.chars() {
            match ch {
                '\\' => out.push_str("\\\\"),
                '"' => out.push_str("\\\""),
                '%' => out.push_str("%%"),
                '$' => out.push_str("$$"),
                other => out.push(other),
            }
        }
        if needs_quotes {
            out.push('"');
        }
        Ok(Self(out))
    }
}

struct EnvEntry(String);

impl TryFrom<(&str, &str)> for EnvEntry {
    type Error = ServiceUnitError;

    fn try_from((key, value): (&str, &str)) -> Result<Self, Self::Error> {
        let valid_key = !key.is_empty()
            && key.bytes().enumerate().all(|(idx, byte)| {
                matches!(
                    (idx, byte),
                    (0, b'A'..=b'Z' | b'a'..=b'z' | b'_')
                        | (1.., b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_')
                )
            });
        if !valid_key {
            return Err(ServiceUnitError::InvalidEnvKey);
        }
        if value.chars().any(|ch| matches!(ch, '\0' | '\n' | '\r')) {
            return Err(ServiceUnitError::ControlCharacter);
        }
        let mut escaped = format!("\"{key}=");
        for ch in value.chars() {
            match ch {
                '\\' => escaped.push_str("\\\\"),
                '"' => escaped.push_str("\\\""),
                '%' => escaped.push_str("%%"),
                other => escaped.push(other),
            }
        }
        escaped.push('"');
        Ok(Self(escaped))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ServiceUnit(String);

impl fmt::Display for ServiceUnit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for ServiceUnit {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl TryFrom<&ServiceUnitSpec> for ServiceUnit {
    type Error = ServiceUnitError;

    fn try_from(spec: &ServiceUnitSpec) -> Result<Self, Self::Error> {
        let _ = ValidatedUnitName::try_from(spec.unit_name.as_str())?;
        if spec.binary.as_os_str().is_empty() {
            return Err(ServiceUnitError::EmptyBinaryPath);
        }
        if !spec.binary.is_absolute() {
            return Err(ServiceUnitError::RelativeBinaryPath);
        }
        if !spec.log_path.is_absolute() {
            return Err(ServiceUnitError::RelativeLogPath);
        }
        let description = DirectiveValue::try_from(spec.description.as_str())?.0;
        let binary_str = spec.binary.to_string_lossy();
        let mut exec_parts = Vec::with_capacity(1 + spec.args.len());
        exec_parts.push(ExecArg::try_from(binary_str.as_ref())?.0);
        for arg in &spec.args {
            exec_parts.push(ExecArg::try_from(arg.as_str())?.0);
        }
        let exec_start = exec_parts.join(" ");
        let profile_env = EnvEntry::try_from(("VMUX_BUILD_PROFILE", spec.profile.as_str()))?.0;
        let mut extra_envs = Vec::with_capacity(spec.environment.len());
        for (key, value) in &spec.environment {
            extra_envs.push(EnvEntry::try_from((key.as_str(), value.as_str()))?.0);
        }
        let log_value = DirectiveValue::try_from(spec.log_path.to_string_lossy().as_ref())?.0;

        let mut content = String::new();
        content.push_str("[Unit]\n");
        content.push_str(&format!("Description={description}\n"));
        content.push_str("After=default.target\n\n");
        content.push_str("[Service]\n");
        content.push_str("Type=simple\n");
        content.push_str(&format!("ExecStart={exec_start}\n"));
        content.push_str("Restart=on-failure\n");
        content.push_str("RestartSec=2\n");
        content.push_str(&format!("Environment={profile_env}\n"));
        for env_entry in extra_envs {
            content.push_str(&format!("Environment={env_entry}\n"));
        }
        content.push_str(&format!("StandardOutput=append:{log_value}\n"));
        content.push_str(&format!("StandardError=append:{log_value}\n\n"));
        content.push_str("[Install]\n");
        content.push_str("WantedBy=default.target\n");
        Ok(Self(content))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SystemdUserDir(pub(super) PathBuf);

impl TryFrom<(Option<&OsStr>, Option<&OsStr>)> for SystemdUserDir {
    type Error = io::Error;

    fn try_from((xdg_config_home, home): (Option<&OsStr>, Option<&OsStr>)) -> io::Result<Self> {
        if let Some(xdg) = xdg_config_home
            && !xdg.is_empty()
            && Path::new(xdg).is_absolute()
        {
            return Ok(Self(PathBuf::from(xdg).join("systemd").join("user")));
        }
        if let Some(home) = home
            && !home.is_empty()
        {
            return Ok(Self(
                PathBuf::from(home)
                    .join(".config")
                    .join("systemd")
                    .join("user"),
            ));
        }
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            "neither XDG_CONFIG_HOME nor HOME environment variable is set",
        ))
    }
}

impl TryFrom<()> for SystemdUserDir {
    type Error = io::Error;

    fn try_from((): ()) -> io::Result<Self> {
        let home = vmux_path::UserHome::current().map(PathBuf::from);
        let xdg_config_home = ServiceEnvConfig::from(ProcessServiceEnv).xdg_config_home;
        Self::try_from((
            xdg_config_home.as_deref(),
            home.as_deref().map(Path::as_os_str),
        ))
    }
}

pub(super) struct SystemdUnitFile(pub(super) PathBuf);

pub(super) type ReconcileUnitFn<'a> = Box<dyn FnOnce(&ServiceUnit) -> io::Result<bool> + 'a>;

impl<'a> From<&'a SystemdUnitFile> for ReconcileUnitFn<'a> {
    fn from(file: &'a SystemdUnitFile) -> Self {
        Box::new(move |unit| {
            let current = match String::try_from(ServiceFs(&file.0)) {
                Ok(content) => Some(content),
                Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                Err(error) => return Err(error),
            };
            if current.as_deref() == Some(unit.as_ref()) {
                return Ok(false);
            }
            if let Some(parent) = file.0.parent() {
                fs::create_dir_all(parent)?;
            }
            ServiceWriteFn::from(ServiceFs(&file.0))(unit.as_ref().as_bytes())?;
            Ok(true)
        })
    }
}

impl TryFrom<&SystemdUnitFile> for bool {
    type Error = io::Error;

    fn try_from(file: &SystemdUnitFile) -> io::Result<Self> {
        match <()>::try_from(ServiceFs(&file.0)) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::env;
    use std::thread;
    use std::time::Duration;

    use super::*;

    #[test]
    fn unit_name_and_generation_match_profile_sections() {
        assert_eq!(
            ServiceUnitSpec::from(("release", Path::new("/"), Path::new("/"))).unit_name,
            format!("{}-service.service", Product::config_name())
        );
        assert_eq!(
            ServiceUnitSpec::from(("dev", Path::new("/"), Path::new("/"))).unit_name,
            format!("{}-service-dev.service", Product::config_name())
        );
        let local_name = ServiceUnitSpec::from(("local", Path::new("/"), Path::new("/"))).unit_name;
        assert!(local_name.starts_with(&format!("{}-service-", Product::config_name())));
        assert!(local_name.ends_with(".service"));
        assert_ne!(
            local_name,
            format!("{}-service-local.service", Product::config_name())
        );

        let spec = ServiceUnitSpec::from((
            "dev",
            Path::new("/usr/local/bin/vmux_service"),
            Path::new("/tmp/vmux-dev.log"),
        ));
        let unit = ServiceUnit::try_from(&spec).expect("valid unit");
        let text = unit.as_ref();
        assert!(text.contains("[Unit]\n"));
        assert!(text.contains("After=default.target\n"));
        assert!(text.contains("[Service]\n"));
        assert!(text.contains("Type=simple\n"));
        assert!(text.contains("ExecStart=/usr/local/bin/vmux_service\n"));
        assert!(text.contains("Restart=on-failure\n"));
        assert!(text.contains("Environment=\"VMUX_BUILD_PROFILE=dev\"\n"));
        assert!(text.contains("StandardOutput=append:/tmp/vmux-dev.log\n"));
        assert!(text.contains("StandardError=append:/tmp/vmux-dev.log\n"));
        assert!(text.contains("[Install]\nWantedBy=default.target\n"));
        assert_eq!(unit.to_string(), text);
        assert_eq!(unit.as_ref(), text);
    }

    #[test]
    fn exec_start_and_directives_escape_spaces_quotes_backslashes_dollars_and_specifiers() {
        let mut spec = ServiceUnitSpec::from((
            "dev",
            Path::new("/opt/Vmux \"Lab\"/bin/vmux_service"),
            Path::new("/var/log/100%vmux.log"),
        ));
        spec.description = "Vmux 100% Daemon".to_string();
        spec.args = vec![
            "--dir".to_string(),
            "/home/user/my $dir\\path".to_string(),
            "%h/spec".to_string(),
            "".to_string(),
        ];
        spec.environment = vec![("VMUX_TAG".to_string(), "a\"b\\c%d".to_string())];

        let unit = ServiceUnit::try_from(&spec).expect("escaped unit");
        let text = unit.as_ref();
        assert!(text.contains("Description=Vmux 100%% Daemon\n"));
        assert!(text.contains(
            "ExecStart=\"/opt/Vmux \\\"Lab\\\"/bin/vmux_service\" --dir \"/home/user/my $$dir\\\\path\" \"%%h/spec\" \"\"\n"
        ));
        assert!(text.contains("Environment=\"VMUX_TAG=a\\\"b\\\\c%%d\"\n"));
        assert!(text.contains("StandardOutput=append:/var/log/100%%vmux.log\n"));
        assert!(text.contains("StandardError=append:/var/log/100%%vmux.log\n"));
    }

    #[test]
    fn spec_rejects_invalid_paths_unit_names_env_keys_and_control_characters() {
        let base = ServiceUnitSpec::from((
            "dev",
            Path::new("/usr/bin/vmux_service"),
            Path::new("/tmp/vmux.log"),
        ));

        let mut bad = base.clone();
        bad.unit_name = "../escape.service".to_string();
        assert_eq!(
            ServiceUnit::try_from(&bad),
            Err(ServiceUnitError::InvalidUnitName)
        );

        let mut bad = base.clone();
        bad.binary = PathBuf::new();
        assert_eq!(
            ServiceUnit::try_from(&bad),
            Err(ServiceUnitError::EmptyBinaryPath)
        );

        let mut bad = base.clone();
        bad.binary = PathBuf::from("relative/vmux_service");
        assert_eq!(
            ServiceUnit::try_from(&bad),
            Err(ServiceUnitError::RelativeBinaryPath)
        );

        let mut bad = base.clone();
        bad.log_path = PathBuf::from("relative.log");
        assert_eq!(
            ServiceUnit::try_from(&bad),
            Err(ServiceUnitError::RelativeLogPath)
        );

        let mut bad = base.clone();
        bad.args = vec!["bad\nline".to_string()];
        assert_eq!(
            ServiceUnit::try_from(&bad),
            Err(ServiceUnitError::ControlCharacter)
        );

        let mut bad = base;
        bad.environment = vec![("1INVALID".to_string(), "ok".to_string())];
        assert_eq!(
            ServiceUnit::try_from(&bad),
            Err(ServiceUnitError::InvalidEnvKey)
        );
    }

    #[test]
    fn systemd_user_dir_resolves_xdg_config_home_with_home_fallback() {
        let xdg = SystemdUserDir::try_from((
            Some(OsStr::new("/custom/xdg")),
            Some(OsStr::new("/home/alice")),
        ))
        .unwrap();
        assert_eq!(xdg.0, PathBuf::from("/custom/xdg/systemd/user"));
        assert_eq!(
            xdg.0.join("vmux-service.service"),
            PathBuf::from("/custom/xdg/systemd/user/vmux-service.service")
        );

        let relative_xdg = SystemdUserDir::try_from((
            Some(OsStr::new("relative/xdg")),
            Some(OsStr::new("/home/alice")),
        ))
        .unwrap();
        assert_eq!(
            relative_xdg.0,
            PathBuf::from("/home/alice/.config/systemd/user")
        );

        let empty_xdg =
            SystemdUserDir::try_from((Some(OsStr::new("")), Some(OsStr::new("/home/alice"))))
                .unwrap();
        assert_eq!(
            empty_xdg.0,
            PathBuf::from("/home/alice/.config/systemd/user")
        );

        let missing = SystemdUserDir::try_from((None, None)).unwrap_err();
        assert_eq!(missing.kind(), io::ErrorKind::NotFound);

        if env::var_os("HOME").is_some() || env::var_os("XDG_CONFIG_HOME").is_some() {
            let current = SystemdUserDir::try_from(()).unwrap();
            assert!(current.0.ends_with(Path::new("systemd/user")));
        }
    }

    #[test]
    fn unit_file_reconcile_writes_skips_matching_rewrites_drift_and_removes() {
        let directory = vmux_test::TempDir::new("vmux-svc-systemd").unwrap();
        let unit_dir =
            SystemdUserDir::try_from((Some(directory.path().as_os_str()), None)).unwrap();
        let spec_v1 = ServiceUnitSpec::from((
            "dev",
            Path::new("/opt/v1/vmux_service"),
            Path::new("/tmp/vmux-dev.log"),
        ));
        let unit_v1 = ServiceUnit::try_from(&spec_v1).unwrap();
        let path = unit_dir.0.join(&spec_v1.unit_name);
        let file = SystemdUnitFile(path.clone());

        assert!(ReconcileUnitFn::from(&file)(&unit_v1).unwrap());
        assert_eq!(fs::read_to_string(&path).unwrap(), unit_v1.as_ref());

        let mtime_before = fs::metadata(&path).unwrap().modified().unwrap();
        thread::sleep(Duration::from_millis(10));
        assert!(!ReconcileUnitFn::from(&file)(&unit_v1).unwrap());
        let mtime_after = fs::metadata(&path).unwrap().modified().unwrap();
        assert_eq!(mtime_before, mtime_after);

        let spec_v2 = ServiceUnitSpec::from((
            "dev",
            Path::new("/opt/v2/vmux_service"),
            Path::new("/tmp/vmux-dev.log"),
        ));
        let unit_v2 = ServiceUnit::try_from(&spec_v2).unwrap();
        assert!(ReconcileUnitFn::from(&file)(&unit_v2).unwrap());
        assert_eq!(fs::read_to_string(&path).unwrap(), unit_v2.as_ref());

        assert!(bool::try_from(&file).unwrap());
        assert!(!path.exists());
        assert!(!bool::try_from(&file).unwrap());
    }
}
