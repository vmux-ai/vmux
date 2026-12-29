use std::error::Error;
use std::fmt;

use bevy_ecs::prelude::Component;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LoginSessionTarget {
    #[default]
    Greetd,
    SshForceCommand,
    GettyOverride,
    DesktopSessionEntry,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct LoginSessionSpec {
    pub binary_path: String,
    pub user: Option<String>,
    pub profile: Option<String>,
    pub root: Option<String>,
    pub vt: u8,
    pub ascii_box: bool,
    pub no_mouse: bool,
    pub target: LoginSessionTarget,
}

impl Default for LoginSessionSpec {
    fn default() -> Self {
        Self {
            binary_path: "/usr/local/bin/vmux".to_owned(),
            user: None,
            profile: None,
            root: None,
            vt: 1,
            ascii_box: false,
            no_mouse: false,
            target: LoginSessionTarget::Greetd,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoginSessionValidationError {
    EmptyBinaryPath,
    RelativeBinaryPath,
    UnsafeCharacters { field: &'static str },
    MissingUser,
    InvalidVt(u8),
}

impl fmt::Display for LoginSessionValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyBinaryPath => write!(f, "login session binary path must not be empty"),
            Self::RelativeBinaryPath => {
                write!(f, "login session binary path must be absolute")
            }
            Self::UnsafeCharacters { field } => {
                write!(
                    f,
                    "login session field `{field}` contains unsafe control or shell characters"
                )
            }
            Self::MissingUser => {
                write!(f, "login session target requires a non-empty user name")
            }
            Self::InvalidVt(vt) => {
                write!(f, "linux virtual terminal must be in 1..=63 (got {vt})")
            }
        }
    }
}

impl Error for LoginSessionValidationError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoginSessionInvocation {
    pub argv: Vec<String>,
    pub command_line: String,
    pub environment: Vec<(&'static str, String)>,
}

impl TryFrom<&LoginSessionSpec> for LoginSessionInvocation {
    type Error = LoginSessionValidationError;

    fn try_from(spec: &LoginSessionSpec) -> Result<Self, Self::Error> {
        let binary = spec.binary_path.trim();
        if binary.is_empty() {
            return Err(LoginSessionValidationError::EmptyBinaryPath);
        }
        if !binary.starts_with('/') {
            return Err(LoginSessionValidationError::RelativeBinaryPath);
        }
        let has_unsafe = |value: &str| {
            value.chars().any(|ch| {
                ch.is_control()
                    || matches!(
                        ch,
                        ';' | '|' | '&' | '$' | '`' | '"' | '\'' | '\\' | '<' | '>'
                    )
            })
        };
        if has_unsafe(binary) || binary.contains(char::is_whitespace) {
            return Err(LoginSessionValidationError::UnsafeCharacters {
                field: "binary_path",
            });
        }
        if !(1..=63).contains(&spec.vt) {
            return Err(LoginSessionValidationError::InvalidVt(spec.vt));
        }
        if let Some(user) = spec.user.as_deref() {
            let trimmed = user.trim();
            if trimmed.is_empty()
                || has_unsafe(trimmed)
                || trimmed.contains(char::is_whitespace)
                || trimmed.contains('/')
            {
                return Err(LoginSessionValidationError::UnsafeCharacters { field: "user" });
            }
        } else if matches!(
            spec.target,
            LoginSessionTarget::Greetd | LoginSessionTarget::GettyOverride
        ) {
            return Err(LoginSessionValidationError::MissingUser);
        }
        let mut argv = vec![
            binary.to_owned(),
            "tui".to_owned(),
            "--login-session".to_owned(),
        ];
        if let Some(profile) = spec.profile.as_deref() {
            let trimmed = profile.trim();
            if trimmed.is_empty() || has_unsafe(trimmed) || trimmed.contains(char::is_whitespace) {
                return Err(LoginSessionValidationError::UnsafeCharacters { field: "profile" });
            }
            argv.push("--profile".to_owned());
            argv.push(trimmed.to_owned());
        }
        if let Some(root) = spec.root.as_deref() {
            let trimmed = root.trim();
            if trimmed.is_empty() || has_unsafe(trimmed) || trimmed.contains(char::is_whitespace) {
                return Err(LoginSessionValidationError::UnsafeCharacters { field: "root" });
            }
            argv.push("--root".to_owned());
            argv.push(trimmed.to_owned());
        }
        if spec.no_mouse {
            argv.push("--no-mouse".to_owned());
        }
        if spec.ascii_box {
            argv.push("--ascii".to_owned());
        }
        let mut environment = vec![("VMUX_LOGIN_SESSION", "1".to_owned())];
        if spec.ascii_box {
            environment.push(("VMUX_ASCII_BOX", "1".to_owned()));
        }
        let command_line = argv.join(" ");
        Ok(Self {
            argv,
            command_line,
            environment,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoginSessionSnippet {
    pub target: LoginSessionTarget,
    pub suggested_path: String,
    pub content: String,
}

impl TryFrom<&LoginSessionSpec> for LoginSessionSnippet {
    type Error = LoginSessionValidationError;

    fn try_from(spec: &LoginSessionSpec) -> Result<Self, Self::Error> {
        let invocation = LoginSessionInvocation::try_from(spec)?;
        let (suggested_path, content) = match spec.target {
            LoginSessionTarget::Greetd => {
                let user = spec
                    .user
                    .as_deref()
                    .map(str::trim)
                    .ok_or(LoginSessionValidationError::MissingUser)?;
                let content = format!(
                    "[terminal]\nvt = {}\n\n[default_session]\ncommand = \"{}\"\nuser = \"{}\"\n",
                    spec.vt, invocation.command_line, user
                );
                ("/etc/greetd/config.toml".to_owned(), content)
            }
            LoginSessionTarget::SshForceCommand => {
                let header = match spec.user.as_deref().map(str::trim) {
                    Some(user) => format!("Match User {user}\n"),
                    None => String::new(),
                };
                let indent = if header.is_empty() { "" } else { "    " };
                let content = format!(
                    "{header}{indent}SetEnv VMUX_LOGIN_SESSION=1\n{indent}ForceCommand {}\n",
                    invocation.command_line
                );
                ("/etc/ssh/sshd_config.d/vmux-login.conf".to_owned(), content)
            }
            LoginSessionTarget::GettyOverride => {
                let user = spec
                    .user
                    .as_deref()
                    .map(str::trim)
                    .ok_or(LoginSessionValidationError::MissingUser)?;
                let path = format!(
                    "/etc/systemd/system/getty@tty{}.service.d/override.conf",
                    spec.vt
                );
                let content = format!(
                    "[Service]\nEnvironment=VMUX_LOGIN_SESSION=1\nExecStart=\nExecStart=-/sbin/agetty --autologin {user} --login-program {} --noclear %I linux\n",
                    invocation.argv[0]
                );
                (path, content)
            }
            LoginSessionTarget::DesktopSessionEntry => {
                let content = format!(
                    "[Desktop Entry]\nName=Vmux TUI\nComment=Vmux terminal multiplexer login session\nExec={}\nType=Application\nTerminal=true\n",
                    invocation.command_line
                );
                (
                    "/usr/share/wayland-sessions/vmux-tui.desktop".to_owned(),
                    content,
                )
            }
        };
        Ok(Self {
            target: spec.target,
            suggested_path,
            content,
        })
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct LoginSessionStatus {
    pub result: Result<(LoginSessionInvocation, LoginSessionSnippet), LoginSessionValidationError>,
}
