use std::fmt;
use std::path::{Path, PathBuf};

use url::Url;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LspUriError {
    InvalidUri,
    UnsupportedScheme,
    InvalidPath,
    RelativePath,
}

impl fmt::Display for LspUriError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUri => f.write_str("invalid LSP file URI"),
            Self::UnsupportedScheme => f.write_str("LSP URI must use the file:// scheme"),
            Self::InvalidPath => f.write_str("LSP file URI contains an invalid path"),
            Self::RelativePath => f.write_str("LSP file URI requires an absolute path"),
        }
    }
}

impl std::error::Error for LspUriError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LspFilePath(pub PathBuf);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LspFileUri(pub String);

struct PercentDecoded(String);

impl TryFrom<&str> for PercentDecoded {
    type Error = LspUriError;

    fn try_from(input: &str) -> Result<Self, Self::Error> {
        let bytes = input.as_bytes();
        let mut decoded = Vec::with_capacity(bytes.len());
        let mut index = 0usize;
        while index < bytes.len() {
            if bytes[index] == b'%' {
                if index + 2 >= bytes.len() {
                    return Err(LspUriError::InvalidPath);
                }
                let hi = (bytes[index + 1] as char)
                    .to_digit(16)
                    .ok_or(LspUriError::InvalidPath)?;
                let lo = (bytes[index + 2] as char)
                    .to_digit(16)
                    .ok_or(LspUriError::InvalidPath)?;
                let byte = ((hi << 4) | lo) as u8;
                if byte == 0 {
                    return Err(LspUriError::InvalidPath);
                }
                decoded.push(byte);
                index += 3;
            } else {
                if bytes[index] == 0 {
                    return Err(LspUriError::InvalidPath);
                }
                decoded.push(bytes[index]);
                index += 1;
            }
        }
        String::from_utf8(decoded)
            .map(Self)
            .map_err(|_| LspUriError::InvalidPath)
    }
}

struct EncodedUriPath(String);

impl From<&str> for EncodedUriPath {
    fn from(raw: &str) -> Self {
        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        let mut out = String::with_capacity(raw.len());
        for byte in raw.as_bytes() {
            let keep = byte.is_ascii_alphanumeric()
                || matches!(
                    *byte,
                    b'/' | b'-'
                        | b'.'
                        | b'_'
                        | b'~'
                        | b'!'
                        | b'$'
                        | b'&'
                        | b'\''
                        | b'('
                        | b')'
                        | b'*'
                        | b'+'
                        | b','
                        | b';'
                        | b'='
                        | b'@'
                        | b':'
                );
            if keep {
                out.push(*byte as char);
            } else {
                out.push('%');
                out.push(HEX[(byte >> 4) as usize] as char);
                out.push(HEX[(byte & 0x0F) as usize] as char);
            }
        }
        Self(out)
    }
}

impl TryFrom<&str> for LspFilePath {
    type Error = LspUriError;

    fn try_from(raw: &str) -> Result<Self, Self::Error> {
        let parsed = Url::parse(raw).map_err(|_| LspUriError::InvalidUri)?;
        if !parsed.scheme().eq_ignore_ascii_case("file") {
            return Err(LspUriError::UnsupportedScheme);
        }
        let decoded = PercentDecoded::try_from(parsed.path())?.0;
        if let Some(host) = parsed.host_str()
            && !host.is_empty()
            && !host.eq_ignore_ascii_case("localhost")
        {
            let rest = decoded.trim_start_matches(['/', '\\']);
            if rest.is_empty() {
                return Err(LspUriError::InvalidPath);
            }
            let normalized = rest.replace('/', "\\");
            return Ok(Self(PathBuf::from(format!("\\\\{host}\\{normalized}"))));
        }
        let stripped = decoded.strip_prefix('/').unwrap_or(&decoded);
        let bytes = stripped.as_bytes();
        if bytes.len() >= 2
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && (bytes.len() == 2 || matches!(bytes[2], b'/' | b'\\'))
        {
            let drive = (bytes[0] as char).to_ascii_uppercase();
            let tail = stripped.get(2..).unwrap_or_default();
            let normalized = if tail.is_empty() {
                format!("{drive}:\\")
            } else {
                format!("{drive}:{}", tail.replace('/', "\\"))
            };
            return Ok(Self(PathBuf::from(normalized)));
        }
        if !decoded.starts_with('/') {
            return Err(LspUriError::InvalidPath);
        }
        Ok(Self(PathBuf::from(decoded)))
    }
}

impl TryFrom<&str> for LspFileUri {
    type Error = LspUriError;

    fn try_from(raw: &str) -> Result<Self, Self::Error> {
        if raw.is_empty() {
            return Err(LspUriError::RelativePath);
        }
        let unc = raw
            .strip_prefix(r"\\?\UNC\")
            .or_else(|| raw.strip_prefix(r"\\?\unc\"))
            .or_else(|| {
                (!raw.starts_with(r"\\?\"))
                    .then(|| raw.strip_prefix(r"\\").or_else(|| raw.strip_prefix("//")))
                    .flatten()
            });
        if let Some(unc) = unc {
            let slash_form = unc.replace('\\', "/");
            let Some((host, rest)) = slash_form.split_once('/') else {
                return Err(LspUriError::InvalidPath);
            };
            let rest = rest.trim_start_matches('/');
            if host.is_empty() || rest.is_empty() {
                return Err(LspUriError::InvalidPath);
            }
            let encoded = EncodedUriPath::from(rest).0;
            return Ok(Self(format!("file://{host}/{encoded}")));
        }
        let candidate = raw.strip_prefix(r"\\?\").unwrap_or(raw);
        let bytes = candidate.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            if bytes.len() > 2 && !matches!(bytes[2], b'\\' | b'/') {
                return Err(LspUriError::RelativePath);
            }
            let drive = (bytes[0] as char).to_ascii_uppercase();
            let tail = candidate.get(2..).unwrap_or_default().replace('\\', "/");
            let encoded = if tail.is_empty() {
                "/".to_string()
            } else {
                EncodedUriPath::from(tail.as_str()).0
            };
            return Ok(Self(format!("file:///{drive}:{encoded}")));
        }
        if candidate.starts_with('/') {
            let encoded = EncodedUriPath::from(candidate).0;
            return Ok(Self(format!("file://{encoded}")));
        }
        Err(LspUriError::RelativePath)
    }
}

impl TryFrom<&Path> for LspFileUri {
    type Error = LspUriError;

    fn try_from(path: &Path) -> Result<Self, Self::Error> {
        if let Some(raw) = path.to_str() {
            return Self::try_from(raw);
        }
        Url::from_file_path(path)
            .map(|url| Self(url.into()))
            .map_err(|()| LspUriError::RelativePath)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_drive_uris_roundtrip_and_normalize_case_and_percent_colons() {
        for uri in [
            "file:///C:/Users/foo/bar.rs",
            "file:///c:/Users/foo/bar.rs",
            "file:///c%3A/Users/foo/bar.rs",
            "file:///C%3a/Users/foo/bar.rs",
            "file://localhost/C:/Users/foo/bar.rs",
            "file:///C:%5CUsers%5Cfoo%5Cbar.rs",
        ] {
            let path = LspFilePath::try_from(uri).unwrap().0;
            assert_eq!(path, PathBuf::from(r"C:\Users\foo\bar.rs"), "{uri}");
            assert_eq!(
                LspFileUri::try_from(path.as_path()).unwrap().0,
                "file:///C:/Users/foo/bar.rs"
            );
        }

        for root_uri in ["file:///C:/", "file:///C:", "file:///c%3A/"] {
            let root = LspFilePath::try_from(root_uri).unwrap().0;
            assert_eq!(root, PathBuf::from(r"C:\"), "{root_uri}");
            assert_eq!(
                LspFileUri::try_from(root.as_path()).unwrap().0,
                "file:///C:/"
            );
        }
    }

    #[test]
    fn windows_paths_with_slashes_spaces_utf8_and_verbatim_prefixes_convert_cleanly() {
        assert_eq!(
            LspFileUri::try_from(Path::new("c:/Users/dev/project/main.rs"))
                .unwrap()
                .0,
            "file:///C:/Users/dev/project/main.rs"
        );
        assert_eq!(
            LspFileUri::try_from(Path::new(r"\\?\C:\Users\dev\my file #1.rs"))
                .unwrap()
                .0,
            "file:///C:/Users/dev/my%20file%20%231.rs"
        );
        let decoded = LspFilePath::try_from("file:///C:/Users/dev/my%20file%20%231.rs")
            .unwrap()
            .0;
        assert_eq!(decoded, PathBuf::from(r"C:\Users\dev\my file #1.rs"));

        let utf8_uri = LspFileUri::try_from(Path::new(r"C:\Users\dev\café.rs"))
            .unwrap()
            .0;
        assert_eq!(utf8_uri, "file:///C:/Users/dev/caf%C3%A9.rs");
        assert_eq!(
            LspFilePath::try_from(utf8_uri.as_str()).unwrap().0,
            PathBuf::from(r"C:\Users\dev\café.rs")
        );
    }

    #[test]
    fn unc_paths_roundtrip_including_verbatim_unc_and_spaces() {
        let path = LspFilePath::try_from("file://server/share/dir/file.rs")
            .unwrap()
            .0;
        assert_eq!(path, PathBuf::from(r"\\server\share\dir\file.rs"));
        assert_eq!(
            LspFileUri::try_from(path.as_path()).unwrap().0,
            "file://server/share/dir/file.rs"
        );

        let spaced_uri = LspFileUri::try_from(Path::new(r"\\?\UNC\server\share\my dir\a.rs"))
            .unwrap()
            .0;
        assert_eq!(spaced_uri, "file://server/share/my%20dir/a.rs");
        assert_eq!(
            LspFilePath::try_from(spaced_uri.as_str()).unwrap().0,
            PathBuf::from(r"\\server\share\my dir\a.rs")
        );
    }

    #[test]
    fn posix_paths_roundtrip_and_invalid_inputs_are_rejected() {
        let posix = LspFilePath::try_from("file:///tmp/my%20proj/main.rs")
            .unwrap()
            .0;
        assert_eq!(posix, PathBuf::from("/tmp/my proj/main.rs"));
        assert_eq!(
            LspFileUri::try_from(posix.as_path()).unwrap().0,
            "file:///tmp/my%20proj/main.rs"
        );
        assert_eq!(
            LspFilePath::try_from("file://localhost/tmp/main.rs")
                .unwrap()
                .0,
            PathBuf::from("/tmp/main.rs")
        );

        assert_eq!(
            LspFilePath::try_from("https://example.com/a.rs"),
            Err(LspUriError::UnsupportedScheme)
        );
        assert_eq!(
            LspFilePath::try_from("not a uri"),
            Err(LspUriError::InvalidUri)
        );
        assert_eq!(
            LspFilePath::try_from("file:///tmp/bad%00.rs"),
            Err(LspUriError::InvalidPath)
        );
        assert_eq!(
            LspFilePath::try_from("file:///tmp/bad%FF.rs"),
            Err(LspUriError::InvalidPath)
        );
        assert_eq!(
            LspFilePath::try_from("file://server/"),
            Err(LspUriError::InvalidPath)
        );
        assert_eq!(
            LspFileUri::try_from(Path::new("relative/file.rs")),
            Err(LspUriError::RelativePath)
        );
        assert_eq!(
            LspFileUri::try_from(Path::new("C:relative.rs")),
            Err(LspUriError::RelativePath)
        );
        assert_eq!(
            LspFileUri::try_from(Path::new(r"\\server\")),
            Err(LspUriError::InvalidPath)
        );
    }
}
