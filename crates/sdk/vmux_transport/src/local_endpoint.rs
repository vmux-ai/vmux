use std::fmt;
use std::io;
use std::path::Path;
use std::str;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PeerCredentials {
    pub uid: u32,
    pub gid: Option<u32>,
    pub pid: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct NamedPipeAddress(String);

impl NamedPipeAddress {
    pub const PREFIX: &'static str = r"\\.\pipe\";
    pub const MAX_LENGTH: usize = 256;

    pub fn for_service(build: &str, profile: &str) -> io::Result<Self> {
        let build = Self::sanitize_segment(build);
        if build.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "service build name must not be empty",
            ));
        }
        let trimmed_profile = profile.trim();
        let name = if trimmed_profile.is_empty() || trimmed_profile.eq_ignore_ascii_case("personal")
        {
            format!("vmux-{build}")
        } else {
            let clean_profile = Self::sanitize_segment(trimmed_profile);
            if clean_profile.is_empty() {
                format!("vmux-{build}")
            } else {
                format!("vmux-{build}-{clean_profile}")
            }
        };
        Self::try_from(format!("{}{name}", Self::PREFIX).as_str())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn pipe_name(&self) -> &str {
        self.0.strip_prefix(Self::PREFIX).unwrap_or(&self.0)
    }

    pub fn wide_null_terminated(&self) -> Vec<u16> {
        let mut wide: Vec<u16> = self.0.encode_utf16().collect();
        wide.push(0);
        wide
    }

    fn sanitize_segment(raw: &str) -> String {
        let mut out = String::with_capacity(raw.len());
        let mut previous_dash = false;
        for ch in raw.trim().chars() {
            if ch.is_ascii_alphanumeric() || ch == '.' || ch == '_' {
                out.push(ch);
                previous_dash = false;
            } else if (ch == '-' || ch.is_whitespace() || matches!(ch, '/' | '\\' | ':'))
                && !out.is_empty()
                && !previous_dash
            {
                out.push('-');
                previous_dash = true;
            }
        }
        while out.ends_with('-') {
            out.pop();
        }
        out
    }
}

impl TryFrom<&str> for NamedPipeAddress {
    type Error = io::Error;

    fn try_from(raw: &str) -> io::Result<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.contains('\0') {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "named pipe address must be non-empty and free of NUL bytes",
            ));
        }
        let prefix_rest = trimmed
            .get(..9)
            .filter(|prefix| {
                prefix.eq_ignore_ascii_case(Self::PREFIX)
                    || prefix.eq_ignore_ascii_case("//./pipe/")
            })
            .and_then(|_| trimmed.get(9..));
        let segment = if let Some(rest) = prefix_rest {
            if rest.is_empty() || rest.contains(['\\', '/']) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "named pipe name must be a single non-empty segment",
                ));
            }
            Self::sanitize_segment(rest)
        } else {
            let file_name = trimmed.rsplit(['\\', '/']).next().unwrap_or(trimmed).trim();
            let mut stem = file_name;
            for suffix in [".sock", ".socket", ".pipe"] {
                if stem.len() > suffix.len() {
                    let split = stem.len() - suffix.len();
                    if let (Some(head), Some(tail)) = (stem.get(..split), stem.get(split..))
                        && tail.eq_ignore_ascii_case(suffix)
                    {
                        stem = head;
                        break;
                    }
                }
            }
            let sanitized = Self::sanitize_segment(stem);
            if sanitized.is_empty() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "socket path has no valid pipe name segment",
                ));
            }
            if sanitized
                .get(..5)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("vmux-"))
                || sanitized.eq_ignore_ascii_case("vmux")
            {
                sanitized
            } else {
                format!("vmux-{sanitized}")
            }
        };
        if segment.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "named pipe segment must not be empty",
            ));
        }
        let full = format!("{}{segment}", Self::PREFIX);
        if full.encode_utf16().count() > Self::MAX_LENGTH {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "named pipe address exceeds 256-character Windows limit",
            ));
        }
        Ok(Self(full))
    }
}

impl TryFrom<&Path> for NamedPipeAddress {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        let text = path.to_str().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "socket path is not valid UTF-8",
            )
        })?;
        Self::try_from(text)
    }
}

impl From<NamedPipeAddress> for String {
    fn from(address: NamedPipeAddress) -> Self {
        address.0
    }
}

impl fmt::Display for NamedPipeAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LinuxExeRequirement {
    pub device: u64,
    pub inode: u64,
    pub path: String,
}

impl LinuxExeRequirement {
    pub const PREFIX: &'static str = "linux-exe:";
    const DELETED_SUFFIX: &'static str = " (deleted)";

    pub fn new(device: u64, inode: u64, path: String) -> io::Result<Self> {
        if !path.starts_with('/')
            || path.len() < 2
            || path.contains(['\0', '\n', '\r'])
            || path.ends_with(Self::DELETED_SUFFIX)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid Linux executable path",
            ));
        }
        Ok(Self {
            device,
            inode,
            path,
        })
    }

    pub fn matches(&self, candidate: &Self) -> bool {
        !candidate.path.ends_with(Self::DELETED_SUFFIX)
            && self.device == candidate.device
            && self.inode == candidate.inode
            && self.path == candidate.path
    }
}

impl TryFrom<&str> for LinuxExeRequirement {
    type Error = io::Error;

    fn try_from(raw: &str) -> io::Result<Self> {
        let rest = raw.strip_prefix(Self::PREFIX).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid Linux executable requirement prefix",
            )
        })?;
        let (device_str, rest) = rest.split_once(':').ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "missing device in Linux executable requirement",
            )
        })?;
        let (inode_str, path) = rest.split_once(':').ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "missing inode in Linux executable requirement",
            )
        })?;
        let device = device_str.parse::<u64>().map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid device in Linux executable requirement",
            )
        })?;
        let inode = inode_str.parse::<u64>().map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid inode in Linux executable requirement",
            )
        })?;
        Self::new(device, inode, path.to_string())
    }
}

impl fmt::Display for LinuxExeRequirement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}{}:{}:{}",
            Self::PREFIX,
            self.device,
            self.inode,
            self.path
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WindowsImageRequirement {
    pub image_path: String,
}

impl WindowsImageRequirement {
    pub const PREFIX: &'static str = "windows-image:";

    pub fn from_image_path(path: &str) -> io::Result<Self> {
        let trimmed = path.trim();
        if trimmed.is_empty() || trimmed.contains(['\0', '\n', '\r']) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid Windows image path",
            ));
        }
        let replaced = trimmed.replace('/', "\\");
        let stripped = if let Some(rest) = replaced
            .get(..8)
            .filter(|prefix| prefix.eq_ignore_ascii_case(r"\\?\UNC\"))
            .and_then(|_| replaced.get(8..))
        {
            format!(r"\\{rest}")
        } else if let Some(rest) = replaced.strip_prefix(r"\\?\") {
            rest.to_string()
        } else {
            replaced
        };
        let is_unc = stripped.starts_with(r"\\");
        let body = stripped.strip_prefix(r"\\").unwrap_or(stripped.as_str());
        let mut normalized = String::with_capacity(stripped.len());
        if is_unc {
            normalized.push_str(r"\\");
        }
        let mut prev_sep = false;
        for ch in body.chars() {
            if ch == '\\' {
                if !prev_sep {
                    normalized.push('\\');
                    prev_sep = true;
                }
            } else {
                normalized.push(ch);
                prev_sep = false;
            }
        }
        while normalized.len() > 3 && normalized.ends_with('\\') {
            normalized.pop();
        }
        if normalized.is_empty() || normalized == r"\\" {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "empty Windows image path",
            ));
        }
        Ok(Self {
            image_path: normalized,
        })
    }

    pub fn matches(&self, candidate: &Self) -> bool {
        self.image_path.eq_ignore_ascii_case(&candidate.image_path)
    }
}

impl TryFrom<&str> for WindowsImageRequirement {
    type Error = io::Error;

    fn try_from(raw: &str) -> io::Result<Self> {
        let rest = raw.strip_prefix(Self::PREFIX).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid Windows image requirement prefix",
            )
        })?;
        Self::from_image_path(rest)
    }
}

impl TryFrom<&Path> for WindowsImageRequirement {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        let text = path.to_str().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "Windows image path is not valid UTF-8",
            )
        })?;
        Self::from_image_path(text)
    }
}

impl fmt::Display for WindowsImageRequirement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", Self::PREFIX, self.image_path)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct HostName(String);

impl HostName {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<&str> for HostName {
    type Error = io::Error;

    fn try_from(raw: &str) -> io::Result<Self> {
        let truncated = raw.split('\0').next().unwrap_or_default();
        let trimmed = truncated.trim().trim_end_matches('.');
        if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid host name",
            ));
        }
        Ok(Self(trimmed.to_string()))
    }
}

impl TryFrom<&[u8]> for HostName {
    type Error = io::Error;

    fn try_from(bytes: &[u8]) -> io::Result<Self> {
        let end = bytes
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(bytes.len());
        let text = str::from_utf8(&bytes[..end])
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        Self::try_from(text)
    }
}

impl TryFrom<&[u16]> for HostName {
    type Error = io::Error;

    fn try_from(units: &[u16]) -> io::Result<Self> {
        let end = units
            .iter()
            .position(|unit| *unit == 0)
            .unwrap_or(units.len());
        let text = String::from_utf16(&units[..end])
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        Self::try_from(text.as_str())
    }
}

impl From<HostName> for String {
    fn from(host: HostName) -> Self {
        host.0
    }
}

impl fmt::Display for HostName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_pipe_normalizes_service_socket_paths_and_existing_pipe_names() {
        let from_win = NamedPipeAddress::try_from(Path::new(
            r"C:\Users\alice\AppData\Local\Vmux\services\vmux-dev.sock",
        ))
        .unwrap();
        assert_eq!(from_win.as_str(), r"\\.\pipe\vmux-dev");
        assert_eq!(from_win.pipe_name(), "vmux-dev");

        let from_unix =
            NamedPipeAddress::try_from(Path::new("/tmp/vmux-release-work.sock")).unwrap();
        assert_eq!(from_unix.as_str(), r"\\.\pipe\vmux-release-work");

        let from_custom = NamedPipeAddress::try_from(Path::new("/tmp/service.sock")).unwrap();
        assert_eq!(from_custom.as_str(), r"\\.\pipe\vmux-service");

        let already_pipe = NamedPipeAddress::try_from(r"\\.\PIPE\vmux-local-team").unwrap();
        assert_eq!(already_pipe.as_str(), r"\\.\pipe\vmux-local-team");

        let forward_pipe = NamedPipeAddress::try_from("//./pipe/vmux-dev").unwrap();
        assert_eq!(forward_pipe.as_str(), r"\\.\pipe\vmux-dev");

        let wide = forward_pipe.wide_null_terminated();
        assert_eq!(wide.last().copied(), Some(0));
        assert_eq!(
            String::from_utf16(&wide[..wide.len() - 1]).unwrap(),
            r"\\.\pipe\vmux-dev"
        );
    }

    #[test]
    fn named_pipe_for_service_and_invalid_inputs() {
        assert_eq!(
            NamedPipeAddress::for_service("dev", "personal")
                .unwrap()
                .as_str(),
            r"\\.\pipe\vmux-dev"
        );
        assert_eq!(
            NamedPipeAddress::for_service("release", "Work/Team Alpha")
                .unwrap()
                .as_str(),
            r"\\.\pipe\vmux-release-Work-Team-Alpha"
        );
        assert!(NamedPipeAddress::for_service("  ", "personal").is_err());
        assert!(NamedPipeAddress::try_from("").is_err());
        assert!(NamedPipeAddress::try_from("vmux\0dev").is_err());
        assert!(NamedPipeAddress::try_from(r"\\.\pipe\").is_err());
        assert!(NamedPipeAddress::try_from(r"\\.\pipe\nested\name").is_err());
        let too_long = format!(r"\\.\pipe\vmux-{}", "a".repeat(250));
        assert!(NamedPipeAddress::try_from(too_long.as_str()).is_err());
    }

    #[test]
    fn linux_exe_requirement_roundtrips_and_enforces_device_inode_and_path() {
        let expected =
            LinuxExeRequirement::new(2049, 987654, "/usr/local/bin/vmux".to_string()).unwrap();
        let encoded = expected.to_string();
        assert_eq!(encoded, "linux-exe:2049:987654:/usr/local/bin/vmux");
        let parsed = LinuxExeRequirement::try_from(encoded.as_str()).unwrap();
        assert_eq!(parsed, expected);
        assert!(expected.matches(&parsed));

        let diff_inode =
            LinuxExeRequirement::new(2049, 987655, "/usr/local/bin/vmux".to_string()).unwrap();
        assert!(!expected.matches(&diff_inode));

        let deleted = LinuxExeRequirement {
            device: 2049,
            inode: 987654,
            path: "/usr/local/bin/vmux (deleted)".to_string(),
        };
        assert!(!expected.matches(&deleted));
        assert!(LinuxExeRequirement::try_from("macos-code:1:2:/bin/sh").is_err());
        assert!(LinuxExeRequirement::try_from("linux-exe:abc:2:/bin/sh").is_err());
        assert!(LinuxExeRequirement::try_from("linux-exe:1:2:relative/bin").is_err());
        assert!(LinuxExeRequirement::try_from("linux-exe:1:2:/bin/sh (deleted)").is_err());
    }

    #[test]
    fn windows_image_requirement_normalizes_prefixes_and_matches_case_insensitively() {
        let expected =
            WindowsImageRequirement::from_image_path(r"\\?\C:\Program Files/Vmux\\vmux.exe")
                .unwrap();
        assert_eq!(expected.image_path, r"C:\Program Files\Vmux\vmux.exe");
        let encoded = expected.to_string();
        assert_eq!(encoded, r"windows-image:C:\Program Files\Vmux\vmux.exe");
        let parsed = WindowsImageRequirement::try_from(encoded.as_str()).unwrap();
        assert_eq!(parsed, expected);

        let mixed_case =
            WindowsImageRequirement::from_image_path(r"c:\program files\vmux\VMUX.EXE").unwrap();
        assert!(expected.matches(&mixed_case));

        let unc =
            WindowsImageRequirement::from_image_path(r"\\?\UNC\fileserver\share\bin\vmux.exe")
                .unwrap();
        assert_eq!(unc.image_path, r"\\fileserver\share\bin\vmux.exe");

        assert!(WindowsImageRequirement::try_from("linux-exe:1:2:/bin/sh").is_err());
        assert!(WindowsImageRequirement::from_image_path("   ").is_err());
        assert!(WindowsImageRequirement::from_image_path("C:\\vmux\0.exe").is_err());
    }

    #[test]
    fn host_name_decodes_utf8_and_utf16_buffers_and_rejects_invalid_values() {
        let mut utf8 = [0u8; 32];
        utf8[..15].copy_from_slice(b"workstation-01.");
        let parsed_utf8 = HostName::try_from(&utf8[..]).unwrap();
        assert_eq!(parsed_utf8.as_str(), "workstation-01");

        let utf16: Vec<u16> = "WIN-DEV-BOX\0extra".encode_utf16().collect();
        let parsed_utf16 = HostName::try_from(utf16.as_slice()).unwrap();
        assert_eq!(parsed_utf16.as_str(), "WIN-DEV-BOX");
        assert_eq!(String::from(parsed_utf16), "WIN-DEV-BOX");

        assert!(HostName::try_from(b"\0\0".as_slice()).is_err());
        assert!(HostName::try_from(b"bad\nhost".as_slice()).is_err());
        assert!(HostName::try_from([0xD800u16, 0].as_slice()).is_err());
    }
}
