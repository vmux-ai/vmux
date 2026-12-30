use std::error::Error;
use std::fmt::{self, Display, Formatter, Write};
use std::{env, str};

use zeroize::Zeroizing;

const KWALLET_NAME: &str = "kdewallet";
const UNAVAILABLE_NEEDLES: &[&str] = &[
    "cannot autolaunch d-bus",
    "dbus-launch",
    "serviceunknown",
    "was not provided by any .service",
    "could not connect",
    "connection refused",
    "failed to connect to bus",
];
const KWALLET_UNAVAILABLE_NEEDLES: &[&str] = &["not running", "unavailable", "cannot"];
const KWALLET_NOT_FOUND_NEEDLES: &[&str] = &["failed to read entry", "does not exist", "not found"];
const LOCKED_NEEDLES: &[&str] = &[
    "locked",
    "dismissed",
    "cancelled",
    "canceled",
    "denied",
    "unauthorized",
    "not authorized",
    "failed to open wallet",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinuxKeyringBackend {
    SecretService,
    KWallet,
}

impl From<LinuxKeyringBackend> for &'static str {
    fn from(backend: LinuxKeyringBackend) -> Self {
        match backend {
            LinuxKeyringBackend::SecretService => "secret-tool",
            LinuxKeyringBackend::KWallet => "kwallet-query",
        }
    }
}

impl Display for LinuxKeyringBackend {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::SecretService => formatter.write_str("org.freedesktop.secrets (secret-tool)"),
            Self::KWallet => formatter.write_str("KWallet (kwallet-query)"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinuxKeyringError {
    Headless(String),
    Unavailable(String),
    LockedOrDenied(String),
    InvalidPayload(String),
}

impl LinuxKeyringError {
    pub fn is_unavailable(&self) -> bool {
        matches!(self, Self::Unavailable(_))
    }

    pub fn is_locked_or_unavailable(&self) -> bool {
        matches!(
            self,
            Self::Headless(_) | Self::Unavailable(_) | Self::LockedOrDenied(_)
        )
    }
}

impl Display for LinuxKeyringError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Headless(message)
            | Self::Unavailable(message)
            | Self::LockedOrDenied(message)
            | Self::InvalidPayload(message) => formatter.write_str(message),
        }
    }
}

impl Error for LinuxKeyringError {}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LinuxKeyringEnvironment {
    pub dbus_session_bus_address: Option<String>,
    pub display: Option<String>,
    pub wayland_display: Option<String>,
    pub xdg_current_desktop: Option<String>,
    pub kde_full_session: Option<String>,
}

struct DesktopSession(bool);

impl From<&LinuxKeyringEnvironment> for DesktopSession {
    fn from(env: &LinuxKeyringEnvironment) -> Self {
        Self(
            [
                env.dbus_session_bus_address.as_deref(),
                env.display.as_deref(),
                env.wayland_display.as_deref(),
            ]
            .into_iter()
            .flatten()
            .any(|value| !value.trim().is_empty()),
        )
    }
}

struct KdeSession(bool);

impl From<&LinuxKeyringEnvironment> for KdeSession {
    fn from(env: &LinuxKeyringEnvironment) -> Self {
        if env.kde_full_session.as_deref().is_some_and(|value| {
            let trimmed = value.trim();
            trimmed.eq_ignore_ascii_case("true")
                || trimmed == "1"
                || trimmed.eq_ignore_ascii_case("yes")
        }) {
            return Self(true);
        }
        Self(env.xdg_current_desktop.as_deref().is_some_and(|desktop| {
            desktop
                .split(':')
                .any(|entry| entry.trim().to_ascii_lowercase().contains("kde"))
        }))
    }
}

impl LinuxKeyringEnvironment {
    pub fn from_env() -> Self {
        let mut env = Self::default();
        for (key, value) in env::vars() {
            match key.as_str() {
                "DBUS_SESSION_BUS_ADDRESS" => env.dbus_session_bus_address = Some(value),
                "DISPLAY" => env.display = Some(value),
                "WAYLAND_DISPLAY" => env.wayland_display = Some(value),
                "XDG_CURRENT_DESKTOP" => env.xdg_current_desktop = Some(value),
                "KDE_FULL_SESSION" => env.kde_full_session = Some(value),
                _ => {}
            }
        }
        env
    }

    pub fn planned_backends(&self) -> Result<Vec<LinuxKeyringBackend>, LinuxKeyringError> {
        if !DesktopSession::from(self).0 {
            return Err(LinuxKeyringError::Headless(
                "Linux keyring unavailable in headless session (DBUS_SESSION_BUS_ADDRESS, DISPLAY, and WAYLAND_DISPLAY are unset); start a desktop session with Freedesktop Secret Service (org.freedesktop.secrets) or KWallet".to_string(),
            ));
        }
        let mut backends = vec![LinuxKeyringBackend::SecretService];
        if KdeSession::from(self).0 {
            backends.push(LinuxKeyringBackend::KWallet);
        }
        Ok(backends)
    }

    pub fn unavailable_diagnostic(&self, detail: &str) -> LinuxKeyringError {
        let guidance = if KdeSession::from(self).0 {
            "install libsecret-tools (`secret-tool`) with an org.freedesktop.secrets provider or kwallet-tools (`kwallet-query`) with KWallet running"
        } else {
            "install libsecret-tools (`secret-tool`) and ensure an org.freedesktop.secrets keyring daemon (such as gnome-keyring) is running"
        };
        LinuxKeyringError::Unavailable(format!("Linux keyring unavailable ({detail}); {guidance}"))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinuxKeyringCommand {
    pub backend: LinuxKeyringBackend,
    pub program: &'static str,
    pub args: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinuxKeyringTarget {
    service: String,
    account: String,
    label: String,
}

pub struct LinuxKeyringClearCommand(pub Option<LinuxKeyringCommand>);

impl From<(&LinuxKeyringTarget, LinuxKeyringBackend)> for LinuxKeyringClearCommand {
    fn from((target, backend): (&LinuxKeyringTarget, LinuxKeyringBackend)) -> Self {
        Self(
            matches!(backend, LinuxKeyringBackend::SecretService).then(|| LinuxKeyringCommand {
                backend,
                program: <&str>::from(backend),
                args: Vec::<String>::from(SecretToolArgs(target, "clear", None)),
            }),
        )
    }
}

pub struct LinuxKeyringSearchCommand(pub Option<LinuxKeyringCommand>);

impl From<(&LinuxKeyringTarget, LinuxKeyringBackend)> for LinuxKeyringSearchCommand {
    fn from((target, backend): (&LinuxKeyringTarget, LinuxKeyringBackend)) -> Self {
        Self(
            matches!(backend, LinuxKeyringBackend::SecretService).then(|| LinuxKeyringCommand {
                backend,
                program: <&str>::from(backend),
                args: Vec::<String>::from(SecretToolArgs(target, "search", None)),
            }),
        )
    }
}

impl LinuxKeyringTarget {
    pub fn new(
        service: impl Into<String>,
        account: impl Into<String>,
        label: impl Into<String>,
    ) -> Result<Self, LinuxKeyringError> {
        let service = service.into().trim().to_string();
        let account = account.into().trim().to_string();
        let label = label.into().trim().to_string();
        if service.is_empty() || account.is_empty() || label.is_empty() {
            return Err(LinuxKeyringError::InvalidPayload(
                "Linux keyring target requires non-empty service, account, and label".to_string(),
            ));
        }
        for field in [&service, &account, &label] {
            if field.contains('\0') || field.contains('\n') || field.contains('\r') {
                return Err(LinuxKeyringError::InvalidPayload(
                    "Linux keyring target cannot contain control characters".to_string(),
                ));
            }
        }
        Ok(Self {
            service,
            account,
            label,
        })
    }

    pub fn lookup_command(&self, backend: LinuxKeyringBackend) -> LinuxKeyringCommand {
        let args = match backend {
            LinuxKeyringBackend::SecretService => {
                Vec::<String>::from(SecretToolArgs(self, "lookup", None))
            }
            LinuxKeyringBackend::KWallet => Vec::<String>::from(KWalletArgs(self, "-r")),
        };
        LinuxKeyringCommand {
            backend,
            program: <&str>::from(backend),
            args,
        }
    }

    pub fn store_command(&self, backend: LinuxKeyringBackend) -> LinuxKeyringCommand {
        let args = match backend {
            LinuxKeyringBackend::SecretService => Vec::<String>::from(SecretToolArgs(
                self,
                "store",
                Some(format!("--label={}", self.label)),
            )),
            LinuxKeyringBackend::KWallet => Vec::<String>::from(KWalletArgs(self, "-w")),
        };
        LinuxKeyringCommand {
            backend,
            program: <&str>::from(backend),
            args,
        }
    }
}

struct SecretToolArgs<'a>(&'a LinuxKeyringTarget, &'a str, Option<String>);

impl From<SecretToolArgs<'_>> for Vec<String> {
    fn from(input: SecretToolArgs<'_>) -> Self {
        let mut args = vec![input.1.to_string()];
        if let Some(option) = input.2 {
            args.push(option);
        }
        args.extend([
            "service".into(),
            input.0.service.clone(),
            "account".into(),
            input.0.account.clone(),
        ]);
        args
    }
}

#[derive(Clone, Copy)]
struct KWalletArgs<'a>(&'a LinuxKeyringTarget, &'a str);

impl From<KWalletArgs<'_>> for Vec<String> {
    fn from(input: KWalletArgs<'_>) -> Self {
        vec![
            KWALLET_NAME.into(),
            "-f".into(),
            input.0.service.clone(),
            input.1.into(),
            input.0.account.clone(),
        ]
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinuxKeyringOutput {
    pub backend: LinuxKeyringBackend,
    pub status_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

pub struct LinuxKeyringSearchFound(pub bool);

impl From<&LinuxKeyringOutput> for LinuxKeyringSearchFound {
    fn from(output: &LinuxKeyringOutput) -> Self {
        Self(output.status_code == Some(0) && !output.stdout.trim().is_empty())
    }
}

impl LinuxKeyringOutput {
    pub fn parse_lookup(&self) -> Result<Option<Zeroizing<Vec<u8>>>, LinuxKeyringError> {
        if let Some(error) = Option::<LinuxKeyringError>::from(StderrClassification(self)) {
            return Err(error);
        }
        let stdout = self.stdout.trim();
        let stderr = self.stderr.trim();
        if self.status_code == Some(0) {
            if stdout.is_empty() {
                return Ok(None);
            }
            return LinuxSecretBytes::try_from(stdout).map(|bytes| Some(bytes.into()));
        }
        if KeyringNotFound::from((self, stderr)).0 {
            return Ok(None);
        }
        Err(LinuxKeyringError::LockedOrDenied(String::from(
            KeyringFailureMessage(self, "lookup", stderr),
        )))
    }

    pub fn parse_write(&self) -> Result<(), LinuxKeyringError> {
        KeyringStatusParsed::try_from((self, "store")).map(|_| ())
    }
}

#[derive(Clone, Copy)]
struct KeyringStatusParsed(());

impl TryFrom<(&LinuxKeyringOutput, &str)> for KeyringStatusParsed {
    type Error = LinuxKeyringError;

    fn try_from((output, operation): (&LinuxKeyringOutput, &str)) -> Result<Self, Self::Error> {
        if let Some(error) = Option::<LinuxKeyringError>::from(StderrClassification(output)) {
            return Err(error);
        }
        if output.status_code == Some(0) {
            return Ok(Self(()));
        }
        Err(LinuxKeyringError::LockedOrDenied(String::from(
            KeyringFailureMessage(output, operation, output.stderr.trim()),
        )))
    }
}

#[derive(Clone, Copy)]
struct KeyringNotFound(bool);

impl From<(&LinuxKeyringOutput, &str)> for KeyringNotFound {
    fn from((output, stderr): (&LinuxKeyringOutput, &str)) -> Self {
        let missing = match output.backend {
            LinuxKeyringBackend::SecretService => {
                output.status_code == Some(1) && stderr.is_empty()
            }
            LinuxKeyringBackend::KWallet => {
                if output.status_code == Some(3) {
                    true
                } else {
                    let lower = stderr.to_ascii_lowercase();
                    output.status_code == Some(1)
                        && (stderr.is_empty()
                            || KWALLET_NOT_FOUND_NEEDLES
                                .iter()
                                .any(|needle| lower.contains(needle)))
                }
            }
        };
        Self(missing)
    }
}

#[derive(Clone, Copy)]
struct StderrClassification<'a>(&'a LinuxKeyringOutput);

impl From<StderrClassification<'_>> for Option<LinuxKeyringError> {
    fn from(input: StderrClassification<'_>) -> Self {
        let output = input.0;
        let stderr = output.stderr.trim();
        if stderr.is_empty() {
            return None;
        }
        let lower = stderr.to_ascii_lowercase();
        let unavailable = UNAVAILABLE_NEEDLES
            .iter()
            .any(|needle| lower.contains(needle))
            || (lower.contains("kwalletd")
                && KWALLET_UNAVAILABLE_NEEDLES
                    .iter()
                    .any(|needle| lower.contains(needle)));
        if unavailable {
            return Some(LinuxKeyringError::Unavailable(format!(
                "{}: {stderr}",
                output.backend
            )));
        }
        if LOCKED_NEEDLES.iter().any(|needle| lower.contains(needle)) {
            return Some(LinuxKeyringError::LockedOrDenied(format!(
                "{}: {stderr}",
                output.backend
            )));
        }
        None
    }
}

#[derive(Clone, Copy)]
struct KeyringFailureMessage<'a>(&'a LinuxKeyringOutput, &'a str, &'a str);

impl From<KeyringFailureMessage<'_>> for String {
    fn from(input: KeyringFailureMessage<'_>) -> Self {
        let (output, operation, stderr) = (input.0, input.1, input.2);
        if !stderr.is_empty() {
            return format!("{} {operation} failed: {stderr}", output.backend);
        }
        match output.status_code {
            Some(code) => format!("{} {operation} exited with status {code}", output.backend),
            None => format!("{} {operation} terminated by signal", output.backend),
        }
    }
}

pub struct LinuxSecretText(Zeroizing<String>);

impl LinuxSecretText {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&[u8]> for LinuxSecretText {
    fn from(bytes: &[u8]) -> Self {
        let mut out = Zeroizing::new(String::with_capacity(bytes.len() * 2));
        for byte in bytes {
            let _ = write!(&mut out, "{byte:02x}");
        }
        Self(out)
    }
}

pub struct LinuxSecretBytes(Zeroizing<Vec<u8>>);

impl From<LinuxSecretBytes> for Zeroizing<Vec<u8>> {
    fn from(value: LinuxSecretBytes) -> Self {
        value.0
    }
}

impl TryFrom<&str> for LinuxSecretBytes {
    type Error = LinuxKeyringError;

    fn try_from(raw: &str) -> Result<Self, Self::Error> {
        let trimmed = raw.trim();
        if trimmed.is_empty() || !trimmed.len().is_multiple_of(2) || !trimmed.is_ascii() {
            return Err(LinuxKeyringError::InvalidPayload(
                "Linux keyring entry is not valid hex-encoded secret data".to_string(),
            ));
        }
        let mut out = Zeroizing::new(Vec::with_capacity(trimmed.len() / 2));
        for chunk in trimmed.as_bytes().chunks_exact(2) {
            let pair = str::from_utf8(chunk).map_err(|_| {
                LinuxKeyringError::InvalidPayload(
                    "Linux keyring entry contains invalid UTF-8".to_string(),
                )
            })?;
            let byte = u8::from_str_radix(pair, 16).map_err(|_| {
                LinuxKeyringError::InvalidPayload(
                    "Linux keyring entry contains invalid hex digit".to_string(),
                )
            })?;
            out.push(byte);
        }
        Ok(Self(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plans_secret_service_and_kwallet_commands_with_attributes() {
        let target =
            LinuxKeyringTarget::new("ai.vmux.safe-storage", "root", "Vmux Safe Storage").unwrap();
        assert_eq!(target.service, "ai.vmux.safe-storage");
        assert_eq!(target.account, "root");
        assert_eq!(target.label, "Vmux Safe Storage");

        let lookup = target.lookup_command(LinuxKeyringBackend::SecretService);
        assert_eq!(lookup.program, "secret-tool");
        assert_eq!(
            lookup.args,
            vec![
                "lookup",
                "service",
                "ai.vmux.safe-storage",
                "account",
                "root"
            ]
        );

        let store = target.store_command(LinuxKeyringBackend::SecretService);
        assert_eq!(store.program, "secret-tool");
        assert_eq!(
            store.args,
            vec![
                "store",
                "--label=Vmux Safe Storage",
                "service",
                "ai.vmux.safe-storage",
                "account",
                "root",
            ]
        );

        let clear = LinuxKeyringClearCommand::from((&target, LinuxKeyringBackend::SecretService))
            .0
            .unwrap();
        assert_eq!(clear.program, "secret-tool");
        assert_eq!(
            clear.args,
            vec![
                "clear",
                "service",
                "ai.vmux.safe-storage",
                "account",
                "root"
            ]
        );

        let search = LinuxKeyringSearchCommand::from((&target, LinuxKeyringBackend::SecretService))
            .0
            .unwrap();
        assert_eq!(
            search.args,
            vec![
                "search",
                "service",
                "ai.vmux.safe-storage",
                "account",
                "root"
            ]
        );

        let kw_lookup = target.lookup_command(LinuxKeyringBackend::KWallet);
        assert_eq!(kw_lookup.program, "kwallet-query");
        assert_eq!(
            kw_lookup.args,
            vec!["kdewallet", "-f", "ai.vmux.safe-storage", "-r", "root"]
        );

        let kw_store = target.store_command(LinuxKeyringBackend::KWallet);
        assert_eq!(kw_store.program, "kwallet-query");
        assert_eq!(
            kw_store.args,
            vec!["kdewallet", "-f", "ai.vmux.safe-storage", "-w", "root"]
        );
        assert!(
            LinuxKeyringClearCommand::from((&target, LinuxKeyringBackend::KWallet))
                .0
                .is_none()
        );
        assert!(
            LinuxKeyringSearchCommand::from((&target, LinuxKeyringBackend::KWallet))
                .0
                .is_none()
        );
    }

    #[test]
    fn rejects_empty_or_control_character_keyring_targets() {
        assert!(LinuxKeyringTarget::new("", "root", "Label").is_err());
        assert!(LinuxKeyringTarget::new("svc", "   ", "Label").is_err());
        assert!(LinuxKeyringTarget::new("svc", "root", "").is_err());
        assert!(LinuxKeyringTarget::new("svc\0bad", "root", "Label").is_err());
        assert!(LinuxKeyringTarget::new("svc", "root\nbad", "Label").is_err());
    }

    #[test]
    fn selects_backends_for_gnome_kde_and_headless_sessions() {
        let headless = LinuxKeyringEnvironment::default();
        assert!(!DesktopSession::from(&headless).0);
        let error = headless.planned_backends().unwrap_err();
        assert!(matches!(error, LinuxKeyringError::Headless(_)));
        assert!(error.to_string().contains("org.freedesktop.secrets"));

        let gnome = LinuxKeyringEnvironment {
            dbus_session_bus_address: Some("unix:path=/run/user/1000/bus".into()),
            xdg_current_desktop: Some("GNOME".into()),
            ..Default::default()
        };
        assert!(!KdeSession::from(&gnome).0);
        assert_eq!(
            gnome.planned_backends().unwrap(),
            vec![LinuxKeyringBackend::SecretService]
        );

        let kde_desktop = LinuxKeyringEnvironment {
            wayland_display: Some("wayland-0".into()),
            xdg_current_desktop: Some("plasma:KDE".into()),
            ..Default::default()
        };
        assert!(KdeSession::from(&kde_desktop).0);
        assert_eq!(
            kde_desktop.planned_backends().unwrap(),
            vec![
                LinuxKeyringBackend::SecretService,
                LinuxKeyringBackend::KWallet,
            ]
        );

        let kde_flag = LinuxKeyringEnvironment {
            display: Some(":0".into()),
            kde_full_session: Some("true".into()),
            ..Default::default()
        };
        assert!(KdeSession::from(&kde_flag).0);
        assert_eq!(
            kde_flag.planned_backends().unwrap(),
            vec![
                LinuxKeyringBackend::SecretService,
                LinuxKeyringBackend::KWallet,
            ]
        );
        assert!(
            kde_flag
                .unavailable_diagnostic("not found")
                .to_string()
                .contains("kwallet-query")
        );
    }

    #[test]
    fn round_trips_binary_secret_payloads_and_rejects_corrupt_hex() {
        let mut raw = b"vmux-safe-storage-root-v1\0".to_vec();
        raw.extend_from_slice(&[0x00, 0x7f, 0x80, 0xff, 0x42]);
        let encoded = LinuxSecretText::from(raw.as_slice());
        assert!(encoded.as_str().is_ascii());
        let with_newline = format!("{}\n", encoded.as_str());
        let decoded =
            Zeroizing::<Vec<u8>>::from(LinuxSecretBytes::try_from(with_newline.as_str()).unwrap());
        assert_eq!(decoded.as_slice(), raw.as_slice());

        assert!(LinuxSecretBytes::try_from("").is_err());
        assert!(LinuxSecretBytes::try_from("abc").is_err());
        assert!(LinuxSecretBytes::try_from("zz").is_err());
    }

    #[test]
    fn parses_secret_tool_and_kwallet_outputs_and_error_classes() {
        let payload = LinuxSecretText::from(b"\xde\xad\xbe\xef".as_slice());

        let found = LinuxKeyringOutput {
            backend: LinuxKeyringBackend::SecretService,
            status_code: Some(0),
            stdout: format!("{}\n", payload.as_str()),
            stderr: String::new(),
        };
        assert_eq!(
            found.parse_lookup().unwrap().unwrap().as_slice(),
            b"\xde\xad\xbe\xef"
        );

        let missing = LinuxKeyringOutput {
            backend: LinuxKeyringBackend::SecretService,
            status_code: Some(1),
            stdout: String::new(),
            stderr: String::new(),
        };
        assert!(missing.parse_lookup().unwrap().is_none());

        let no_dbus = LinuxKeyringOutput {
            backend: LinuxKeyringBackend::SecretService,
            status_code: Some(1),
            stdout: String::new(),
            stderr: "secret-tool: Cannot autolaunch D-Bus without X11 $DISPLAY".into(),
        };
        assert!(no_dbus.parse_lookup().unwrap_err().is_unavailable());

        let no_service = LinuxKeyringOutput {
            backend: LinuxKeyringBackend::SecretService,
            status_code: Some(1),
            stdout: String::new(),
            stderr: "The name org.freedesktop.secrets was not provided by any .service files"
                .into(),
        };
        assert!(no_service.parse_write().unwrap_err().is_unavailable());

        let locked = LinuxKeyringOutput {
            backend: LinuxKeyringBackend::SecretService,
            status_code: Some(1),
            stdout: String::new(),
            stderr: "secret-tool: Cannot create an item in a locked collection".into(),
        };
        assert!(matches!(
            locked.parse_write().unwrap_err(),
            LinuxKeyringError::LockedOrDenied(_)
        ));

        let kw_missing = LinuxKeyringOutput {
            backend: LinuxKeyringBackend::KWallet,
            status_code: Some(1),
            stdout: String::new(),
            stderr: "Failed to read entry root from ai.vmux.safe-storage folder".into(),
        };
        assert!(kw_missing.parse_lookup().unwrap().is_none());

        let kw_no_folder = LinuxKeyringOutput {
            backend: LinuxKeyringBackend::KWallet,
            status_code: Some(3),
            stdout: String::new(),
            stderr: String::new(),
        };
        assert!(kw_no_folder.parse_lookup().unwrap().is_none());

        let kw_locked = LinuxKeyringOutput {
            backend: LinuxKeyringBackend::KWallet,
            status_code: Some(2),
            stdout: String::new(),
            stderr: "Failed to open wallet kdewallet".into(),
        };
        assert!(matches!(
            kw_locked.parse_lookup().unwrap_err(),
            LinuxKeyringError::LockedOrDenied(_)
        ));

        let search_hit = LinuxKeyringOutput {
            backend: LinuxKeyringBackend::SecretService,
            status_code: Some(0),
            stdout: "[/org/freedesktop/secrets/collection/login/1]\nlabel = Vmux Safe Storage\n"
                .into(),
            stderr: String::new(),
        };
        assert!(LinuxKeyringSearchFound::from(&search_hit).0);
    }
}
