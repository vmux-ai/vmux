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

impl From<()> for LinuxKeyringEnvironment {
    fn from((): ()) -> Self {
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
}

impl TryFrom<&LinuxKeyringEnvironment> for Vec<LinuxKeyringBackend> {
    type Error = LinuxKeyringError;

    fn try_from(env: &LinuxKeyringEnvironment) -> Result<Self, Self::Error> {
        let has_desktop = [
            env.dbus_session_bus_address.as_deref(),
            env.display.as_deref(),
            env.wayland_display.as_deref(),
        ]
        .into_iter()
        .flatten()
        .any(|value| !value.trim().is_empty());
        if !has_desktop {
            return Err(LinuxKeyringError::Headless(
                "Linux keyring unavailable in headless session (DBUS_SESSION_BUS_ADDRESS, DISPLAY, and WAYLAND_DISPLAY are unset); start a desktop session with Freedesktop Secret Service (org.freedesktop.secrets) or KWallet".to_string(),
            ));
        }
        let kde = env.kde_full_session.as_deref().is_some_and(|value| {
            let trimmed = value.trim();
            trimmed.eq_ignore_ascii_case("true")
                || trimmed == "1"
                || trimmed.eq_ignore_ascii_case("yes")
        }) || env.xdg_current_desktop.as_deref().is_some_and(|desktop| {
            desktop
                .split(':')
                .any(|entry| entry.trim().to_ascii_lowercase().contains("kde"))
        });
        let mut backends = vec![LinuxKeyringBackend::SecretService];
        if kde {
            backends.push(LinuxKeyringBackend::KWallet);
        }
        Ok(backends)
    }
}

impl From<(&LinuxKeyringEnvironment, &str)> for LinuxKeyringError {
    fn from((env, detail): (&LinuxKeyringEnvironment, &str)) -> Self {
        let kde = env.kde_full_session.as_deref().is_some_and(|value| {
            let trimmed = value.trim();
            trimmed.eq_ignore_ascii_case("true")
                || trimmed == "1"
                || trimmed.eq_ignore_ascii_case("yes")
        }) || env.xdg_current_desktop.as_deref().is_some_and(|desktop| {
            desktop
                .split(':')
                .any(|entry| entry.trim().to_ascii_lowercase().contains("kde"))
        });
        let guidance = if kde {
            "install libsecret-tools (`secret-tool`) with an org.freedesktop.secrets provider or kwallet-tools (`kwallet-query`) with KWallet running"
        } else {
            "install libsecret-tools (`secret-tool`) and ensure an org.freedesktop.secrets keyring daemon (such as gnome-keyring) is running"
        };
        Self::Unavailable(format!("Linux keyring unavailable ({detail}); {guidance}"))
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

impl<S: Into<String>, A: Into<String>, L: Into<String>> TryFrom<(S, A, L)> for LinuxKeyringTarget {
    type Error = LinuxKeyringError;

    fn try_from((service, account, label): (S, A, L)) -> Result<Self, Self::Error> {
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
}

impl From<(&LinuxKeyringTarget, LinuxKeyringBackend)> for LinuxKeyringCommand {
    fn from((target, backend): (&LinuxKeyringTarget, LinuxKeyringBackend)) -> Self {
        let args = match backend {
            LinuxKeyringBackend::SecretService => {
                Vec::<String>::from(SecretToolArgs(target, "lookup", None))
            }
            LinuxKeyringBackend::KWallet => Vec::<String>::from(KWalletArgs(target, "-r")),
        };
        Self {
            backend,
            program: <&str>::from(backend),
            args,
        }
    }
}

impl From<(&LinuxKeyringTarget, LinuxKeyringBackend, bool)> for LinuxKeyringCommand {
    fn from((target, backend, store): (&LinuxKeyringTarget, LinuxKeyringBackend, bool)) -> Self {
        if !store {
            return Self::from((target, backend));
        }
        let args = match backend {
            LinuxKeyringBackend::SecretService => Vec::<String>::from(SecretToolArgs(
                target,
                "store",
                Some(format!("--label={}", target.label)),
            )),
            LinuxKeyringBackend::KWallet => Vec::<String>::from(KWalletArgs(target, "-w")),
        };
        Self {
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

impl TryFrom<&LinuxKeyringOutput> for LinuxKeyringError {
    type Error = ();

    fn try_from(output: &LinuxKeyringOutput) -> Result<Self, Self::Error> {
        let stderr = output.stderr.trim();
        if stderr.is_empty() {
            return Err(());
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
            return Ok(Self::Unavailable(format!("{}: {stderr}", output.backend)));
        }
        if LOCKED_NEEDLES.iter().any(|needle| lower.contains(needle)) {
            return Ok(Self::LockedOrDenied(format!(
                "{}: {stderr}",
                output.backend
            )));
        }
        Err(())
    }
}

impl From<(&LinuxKeyringOutput, &str, &str)> for LinuxKeyringError {
    fn from((output, operation, stderr): (&LinuxKeyringOutput, &str, &str)) -> Self {
        let detail = if !stderr.is_empty() {
            format!("{} {operation} failed: {stderr}", output.backend)
        } else if let Some(code) = output.status_code {
            format!("{} {operation} exited with status {code}", output.backend)
        } else {
            format!("{} {operation} terminated by signal", output.backend)
        };
        Self::LockedOrDenied(detail)
    }
}

impl TryFrom<&LinuxKeyringOutput> for Option<Zeroizing<Vec<u8>>> {
    type Error = LinuxKeyringError;

    fn try_from(output: &LinuxKeyringOutput) -> Result<Self, Self::Error> {
        if let Ok(error) = LinuxKeyringError::try_from(output) {
            return Err(error);
        }
        let stdout = output.stdout.trim();
        let stderr = output.stderr.trim();
        if output.status_code == Some(0) {
            if stdout.is_empty() {
                return Ok(None);
            }
            return LinuxSecretBytes::try_from(stdout).map(|bytes| Some(bytes.into()));
        }
        let missing = match output.backend {
            LinuxKeyringBackend::SecretService => {
                output.status_code == Some(1) && stderr.is_empty()
            }
            LinuxKeyringBackend::KWallet => {
                output.status_code == Some(3)
                    || (output.status_code == Some(1)
                        && (stderr.is_empty()
                            || KWALLET_NOT_FOUND_NEEDLES
                                .iter()
                                .any(|needle| stderr.to_ascii_lowercase().contains(needle))))
            }
        };
        if missing {
            return Ok(None);
        }
        Err(LinuxKeyringError::from((output, "lookup", stderr)))
    }
}

impl TryFrom<&LinuxKeyringOutput> for () {
    type Error = LinuxKeyringError;

    fn try_from(output: &LinuxKeyringOutput) -> Result<Self, Self::Error> {
        if let Ok(error) = LinuxKeyringError::try_from(output) {
            return Err(error);
        }
        if output.status_code == Some(0) {
            return Ok(());
        }
        Err(LinuxKeyringError::from((
            output,
            "store",
            output.stderr.trim(),
        )))
    }
}

pub struct LinuxSecretText(Zeroizing<String>);

impl AsRef<str> for LinuxSecretText {
    fn as_ref(&self) -> &str {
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
            LinuxKeyringTarget::try_from(("ai.vmux.safe-storage", "root", "Vmux Safe Storage"))
                .unwrap();
        assert_eq!(target.service, "ai.vmux.safe-storage");
        assert_eq!(target.account, "root");
        assert_eq!(target.label, "Vmux Safe Storage");

        let lookup = LinuxKeyringCommand::from((&target, LinuxKeyringBackend::SecretService));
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

        let store = LinuxKeyringCommand::from((&target, LinuxKeyringBackend::SecretService, true));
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

        let kw_lookup = LinuxKeyringCommand::from((&target, LinuxKeyringBackend::KWallet));
        assert_eq!(kw_lookup.program, "kwallet-query");
        assert_eq!(
            kw_lookup.args,
            vec!["kdewallet", "-f", "ai.vmux.safe-storage", "-r", "root"]
        );

        let kw_store = LinuxKeyringCommand::from((&target, LinuxKeyringBackend::KWallet, true));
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
        assert!(LinuxKeyringTarget::try_from(("", "root", "Label")).is_err());
        assert!(LinuxKeyringTarget::try_from(("svc", "   ", "Label")).is_err());
        assert!(LinuxKeyringTarget::try_from(("svc", "root", "")).is_err());
        assert!(LinuxKeyringTarget::try_from(("svc\0bad", "root", "Label")).is_err());
        assert!(LinuxKeyringTarget::try_from(("svc", "root\nbad", "Label")).is_err());
    }

    #[test]
    fn selects_backends_for_gnome_kde_and_headless_sessions() {
        let headless = LinuxKeyringEnvironment::default();
        let error = Vec::<LinuxKeyringBackend>::try_from(&headless).unwrap_err();
        assert!(matches!(error, LinuxKeyringError::Headless(_)));
        assert!(error.to_string().contains("org.freedesktop.secrets"));

        let gnome = LinuxKeyringEnvironment {
            dbus_session_bus_address: Some("unix:path=/run/user/1000/bus".into()),
            xdg_current_desktop: Some("GNOME".into()),
            ..Default::default()
        };
        assert_eq!(
            Vec::<LinuxKeyringBackend>::try_from(&gnome).unwrap(),
            vec![LinuxKeyringBackend::SecretService]
        );

        let kde_desktop = LinuxKeyringEnvironment {
            wayland_display: Some("wayland-0".into()),
            xdg_current_desktop: Some("plasma:KDE".into()),
            ..Default::default()
        };
        assert_eq!(
            Vec::<LinuxKeyringBackend>::try_from(&kde_desktop).unwrap(),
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
        assert_eq!(
            Vec::<LinuxKeyringBackend>::try_from(&kde_flag).unwrap(),
            vec![
                LinuxKeyringBackend::SecretService,
                LinuxKeyringBackend::KWallet,
            ]
        );
        assert!(
            LinuxKeyringError::from((&kde_flag, "not found"))
                .to_string()
                .contains("kwallet-query")
        );
    }

    #[test]
    fn round_trips_binary_secret_payloads_and_rejects_corrupt_hex() {
        let mut raw = b"vmux-safe-storage-root-v1\0".to_vec();
        raw.extend_from_slice(&[0x00, 0x7f, 0x80, 0xff, 0x42]);
        let encoded = LinuxSecretText::from(raw.as_slice());
        assert!(encoded.as_ref().is_ascii());
        let with_newline = format!("{}\n", encoded.as_ref());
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
            stdout: format!("{}\n", payload.as_ref()),
            stderr: String::new(),
        };
        assert_eq!(
            Option::<Zeroizing<Vec<u8>>>::try_from(&found)
                .unwrap()
                .unwrap()
                .as_slice(),
            b"\xde\xad\xbe\xef"
        );

        let missing = LinuxKeyringOutput {
            backend: LinuxKeyringBackend::SecretService,
            status_code: Some(1),
            stdout: String::new(),
            stderr: String::new(),
        };
        assert!(
            Option::<Zeroizing<Vec<u8>>>::try_from(&missing)
                .unwrap()
                .is_none()
        );

        let no_dbus = LinuxKeyringOutput {
            backend: LinuxKeyringBackend::SecretService,
            status_code: Some(1),
            stdout: String::new(),
            stderr: "secret-tool: Cannot autolaunch D-Bus without X11 $DISPLAY".into(),
        };
        assert!(matches!(
            Option::<Zeroizing<Vec<u8>>>::try_from(&no_dbus).unwrap_err(),
            LinuxKeyringError::Unavailable(_)
        ));

        let no_service = LinuxKeyringOutput {
            backend: LinuxKeyringBackend::SecretService,
            status_code: Some(1),
            stdout: String::new(),
            stderr: "The name org.freedesktop.secrets was not provided by any .service files"
                .into(),
        };
        assert!(matches!(
            <()>::try_from(&no_service).unwrap_err(),
            LinuxKeyringError::Unavailable(_)
        ));

        let locked = LinuxKeyringOutput {
            backend: LinuxKeyringBackend::SecretService,
            status_code: Some(1),
            stdout: String::new(),
            stderr: "secret-tool: Cannot create an item in a locked collection".into(),
        };
        assert!(matches!(
            <()>::try_from(&locked).unwrap_err(),
            LinuxKeyringError::LockedOrDenied(_)
        ));

        let kw_missing = LinuxKeyringOutput {
            backend: LinuxKeyringBackend::KWallet,
            status_code: Some(1),
            stdout: String::new(),
            stderr: "Failed to read entry root from ai.vmux.safe-storage folder".into(),
        };
        assert!(
            Option::<Zeroizing<Vec<u8>>>::try_from(&kw_missing)
                .unwrap()
                .is_none()
        );

        let kw_no_folder = LinuxKeyringOutput {
            backend: LinuxKeyringBackend::KWallet,
            status_code: Some(3),
            stdout: String::new(),
            stderr: String::new(),
        };
        assert!(
            Option::<Zeroizing<Vec<u8>>>::try_from(&kw_no_folder)
                .unwrap()
                .is_none()
        );

        let kw_locked = LinuxKeyringOutput {
            backend: LinuxKeyringBackend::KWallet,
            status_code: Some(2),
            stdout: String::new(),
            stderr: "Failed to open wallet kdewallet".into(),
        };
        assert!(matches!(
            Option::<Zeroizing<Vec<u8>>>::try_from(&kw_locked).unwrap_err(),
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
