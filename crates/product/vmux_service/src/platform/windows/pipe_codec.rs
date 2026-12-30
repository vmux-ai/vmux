use std::error::Error;
use std::fmt;
use std::path::Path;

use vmux_profile::Product;

pub(super) const WINDOWS_NAMED_PIPE_PREFIX: &str = r"\\.\pipe\";
pub(super) const WINDOWS_NAMED_PIPE_MAX_LEN: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum NamedPipeError {
    EmptyProduct,
    EmptyProfile,
    EmptyRole,
    InvalidPipePath,
    ExceedsMaxLength,
}

impl fmt::Display for NamedPipeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyProduct => f.write_str("Windows named pipe product must not be empty"),
            Self::EmptyProfile => f.write_str("Windows named pipe profile must not be empty"),
            Self::EmptyRole => f.write_str("Windows named pipe role must not be empty"),
            Self::InvalidPipePath => f.write_str("invalid Windows named pipe path"),
            Self::ExceedsMaxLength => {
                f.write_str("Windows named pipe path exceeds 256-character limit")
            }
        }
    }
}

impl Error for NamedPipeError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct NamedPipeSpec {
    pub(super) product: String,
    pub(super) profile: String,
    pub(super) role: String,
}

impl From<(&str, &str)> for NamedPipeSpec {
    fn from((profile, role): (&str, &str)) -> Self {
        Self {
            product: Product::config_name().to_string(),
            profile: profile.to_string(),
            role: role.to_string(),
        }
    }
}

impl From<(&Path, &str)> for NamedPipeSpec {
    fn from((path, profile): (&Path, &str)) -> Self {
        let raw = path.to_string_lossy();
        let leaf = raw.rsplit(['/', '\\']).next().unwrap_or("");
        let stem = leaf.rsplit_once('.').map_or(leaf, |(stem, _)| stem).trim();
        let role = if stem.is_empty() { "service" } else { stem };
        Self::from((profile, role))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct WindowsNamedPipe(pub(super) String);

impl fmt::Display for WindowsNamedPipe {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for WindowsNamedPipe {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl AsRef<Path> for WindowsNamedPipe {
    fn as_ref(&self) -> &Path {
        Path::new(&self.0)
    }
}

impl TryFrom<&NamedPipeSpec> for WindowsNamedPipe {
    type Error = NamedPipeError;

    fn try_from(spec: &NamedPipeSpec) -> Result<Self, Self::Error> {
        let sanitize = |raw: &str| {
            let mut out = String::with_capacity(raw.len());
            let mut pending_dash = false;
            for ch in raw.chars() {
                if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.') {
                    if pending_dash && !out.is_empty() {
                        out.push('-');
                    }
                    pending_dash = false;
                    out.push(ch.to_ascii_lowercase());
                } else {
                    pending_dash = true;
                }
            }
            out.trim_matches(|ch| matches!(ch, '-' | '.')).to_string()
        };
        let product = sanitize(&spec.product);
        if product.is_empty() {
            return Err(NamedPipeError::EmptyProduct);
        }
        let profile = sanitize(&spec.profile);
        if profile.is_empty() {
            return Err(NamedPipeError::EmptyProfile);
        }
        let role = sanitize(&spec.role);
        if role.is_empty() {
            return Err(NamedPipeError::EmptyRole);
        }
        let full_name = format!("{product}-{profile}-{role}");
        let max_name_len = WINDOWS_NAMED_PIPE_MAX_LEN - WINDOWS_NAMED_PIPE_PREFIX.len();
        let bounded_name = if full_name.len() <= max_name_len {
            full_name
        } else {
            let mut hash: u32 = 0x811c_9dc5;
            for byte in full_name.as_bytes() {
                hash ^= u32::from(*byte);
                hash = hash.wrapping_mul(0x0100_0193);
            }
            let suffix = format!("{hash:08x}");
            let keep = max_name_len.saturating_sub(suffix.len() + 1);
            let prefix = full_name
                .get(..keep)
                .unwrap_or(&full_name)
                .trim_end_matches('-');
            format!("{prefix}-{suffix}")
        };
        Ok(Self(format!("{WINDOWS_NAMED_PIPE_PREFIX}{bounded_name}")))
    }
}

impl TryFrom<&str> for WindowsNamedPipe {
    type Error = NamedPipeError;

    fn try_from(raw: &str) -> Result<Self, Self::Error> {
        if raw.len() > WINDOWS_NAMED_PIPE_MAX_LEN {
            return Err(NamedPipeError::ExceedsMaxLength);
        }
        let Some(name) = raw.strip_prefix(WINDOWS_NAMED_PIPE_PREFIX) else {
            return Err(NamedPipeError::InvalidPipePath);
        };
        let valid = !name.is_empty()
            && name.chars().all(|ch| {
                ch.is_ascii()
                    && !ch.is_ascii_control()
                    && !ch.is_ascii_whitespace()
                    && !matches!(ch, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
            });
        if !valid {
            return Err(NamedPipeError::InvalidPipePath);
        }
        Ok(Self(raw.to_string()))
    }
}

impl TryFrom<(&Path, &str)> for WindowsNamedPipe {
    type Error = NamedPipeError;

    fn try_from((path, profile): (&Path, &str)) -> Result<Self, Self::Error> {
        let raw = path.to_string_lossy();
        if raw.starts_with(WINDOWS_NAMED_PIPE_PREFIX) {
            return Self::try_from(raw.as_ref());
        }
        Self::try_from(&NamedPipeSpec::from((path, profile)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn product_slug() -> String {
        Product::config_name()
            .trim_start_matches('.')
            .to_ascii_lowercase()
    }

    #[test]
    fn builds_standard_service_and_control_named_pipe_paths() {
        let slug = product_slug();
        let service =
            WindowsNamedPipe::try_from(&NamedPipeSpec::from(("release", "service"))).unwrap();
        assert_eq!(
            service.0.as_str(),
            format!(r"\\.\pipe\{slug}-release-service")
        );
        assert_eq!(
            service
                .0
                .strip_prefix(WINDOWS_NAMED_PIPE_PREFIX)
                .unwrap_or(&service.0),
            format!("{slug}-release-service")
        );
        assert_eq!(service.to_string(), service.0);
        assert_eq!(
            AsRef::<Path>::as_ref(&service),
            Path::new(service.0.as_str())
        );
        assert_eq!(AsRef::<str>::as_ref(&service), service.0.as_str());

        let control = WindowsNamedPipe::try_from(&NamedPipeSpec::from(("dev", "control"))).unwrap();
        assert_eq!(control.0.as_str(), format!(r"\\.\pipe\{slug}-dev-control"));
    }

    #[test]
    fn sanitizes_invalid_pipe_characters_and_preserves_valid_tokens() {
        let slug = product_slug();
        let spec = NamedPipeSpec::from(("Work/Dev\\Test:1 *?\"<>|", "Control Pane\t01"));
        let pipe = WindowsNamedPipe::try_from(&spec).unwrap();
        assert_eq!(
            pipe.0.as_str(),
            format!(r"\\.\pipe\{slug}-work-dev-test-1-control-pane-01")
        );
        assert_eq!(WindowsNamedPipe::try_from(pipe.0.as_str()), Ok(pipe));
    }

    #[test]
    fn enforces_256_char_windows_pipe_limit_without_colliding_long_profiles() {
        let long_a = format!("{}a", "x".repeat(300));
        let long_b = format!("{}b", "x".repeat(300));
        let pipe_a =
            WindowsNamedPipe::try_from(&NamedPipeSpec::from((long_a.as_str(), "service"))).unwrap();
        let pipe_b =
            WindowsNamedPipe::try_from(&NamedPipeSpec::from((long_b.as_str(), "service"))).unwrap();

        assert!(pipe_a.0.len() <= WINDOWS_NAMED_PIPE_MAX_LEN);
        assert!(pipe_b.0.len() <= WINDOWS_NAMED_PIPE_MAX_LEN);
        assert_ne!(pipe_a, pipe_b);
        assert!(WindowsNamedPipe::try_from(pipe_a.0.as_str()).is_ok());

        let exact = format!(
            "{WINDOWS_NAMED_PIPE_PREFIX}{}",
            "a".repeat(WINDOWS_NAMED_PIPE_MAX_LEN - WINDOWS_NAMED_PIPE_PREFIX.len())
        );
        assert!(WindowsNamedPipe::try_from(exact.as_str()).is_ok());

        let too_long = format!("{exact}b");
        assert_eq!(
            WindowsNamedPipe::try_from(too_long.as_str()),
            Err(NamedPipeError::ExceedsMaxLength)
        );
    }

    #[test]
    fn rejects_empty_segments_and_invalid_raw_pipe_paths() {
        assert_eq!(
            WindowsNamedPipe::try_from(&NamedPipeSpec {
                product: "///".to_string(),
                profile: "dev".to_string(),
                role: "service".to_string(),
            }),
            Err(NamedPipeError::EmptyProduct)
        );
        assert_eq!(
            WindowsNamedPipe::try_from(&NamedPipeSpec::from(("   ***   ", "service"))),
            Err(NamedPipeError::EmptyProfile)
        );
        assert_eq!(
            WindowsNamedPipe::try_from(&NamedPipeSpec::from(("dev", "\\/"))),
            Err(NamedPipeError::EmptyRole)
        );
        assert_eq!(
            WindowsNamedPipe::try_from(r"\\.\pipe\"),
            Err(NamedPipeError::InvalidPipePath)
        );
        assert_eq!(
            WindowsNamedPipe::try_from(r"\\.\pipe\nested\name"),
            Err(NamedPipeError::InvalidPipePath)
        );
        assert_eq!(
            WindowsNamedPipe::try_from(r"\\.\pipe\bad name"),
            Err(NamedPipeError::InvalidPipePath)
        );
        assert_eq!(
            WindowsNamedPipe::try_from("/tmp/vmux.sock"),
            Err(NamedPipeError::InvalidPipePath)
        );
    }

    #[test]
    fn derives_pipe_from_socket_path_or_passes_through_existing_pipe() {
        let slug = product_slug();
        let from_sock = WindowsNamedPipe::try_from((
            Path::new(r"C:\Users\alice\AppData\Local\Vmux\control.sock"),
            "release",
        ))
        .unwrap();
        assert_eq!(
            from_sock.0.as_str(),
            format!(r"\\.\pipe\{slug}-release-control")
        );

        let passthrough =
            WindowsNamedPipe::try_from((Path::new(r"\\.\pipe\vmux-custom-ipc"), "dev")).unwrap();
        assert_eq!(passthrough.0.as_str(), r"\\.\pipe\vmux-custom-ipc");
        assert!(passthrough.0.starts_with(WINDOWS_NAMED_PIPE_PREFIX));
        assert!(!r"C:\vmux\service.sock".starts_with(WINDOWS_NAMED_PIPE_PREFIX));
    }
}
