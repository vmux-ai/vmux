use std::fmt;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use sha2::{Digest, Sha256};
use vmux_http::client::{
    HttpClient, HttpClientConfig, HttpClientError, HttpClientRequest, RedirectPolicy,
};

use crate::package_path::{PackagePathError, Sha256Digest};

pub const PACKAGE_MAX_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DownloadError {
    Canceled,
    InvalidUrl(String),
    UntrustedUrl,
    Http(String),
    HttpStatus(u16),
    SizeOverflow,
    SizeLimitExceeded { max_bytes: u64 },
    InvalidUtf8(String),
    ChecksumNotFound(String),
    InvalidChecksum(PackagePathError),
    ChecksumMismatch { expected: String, actual: String },
    Io(String),
}

impl fmt::Display for DownloadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Canceled => formatter.write_str("download canceled"),
            Self::InvalidUrl(detail)
            | Self::Http(detail)
            | Self::InvalidUtf8(detail)
            | Self::Io(detail) => formatter.write_str(detail),
            Self::UntrustedUrl => formatter.write_str("download URL must use HTTPS"),
            Self::HttpStatus(status) => write!(formatter, "http {status}"),
            Self::SizeOverflow => formatter.write_str("download size overflow"),
            Self::SizeLimitExceeded { max_bytes } => {
                write!(formatter, "download exceeds {max_bytes} bytes")
            }
            Self::ChecksumNotFound(filename) => {
                write!(formatter, "checksum not found for {filename}")
            }
            Self::InvalidChecksum(error) => error.fmt(formatter),
            Self::ChecksumMismatch { expected, actual } => {
                write!(
                    formatter,
                    "SHA-256 mismatch: expected {expected}, got {actual}"
                )
            }
        }
    }
}

impl std::error::Error for DownloadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InvalidChecksum(error) => Some(error),
            _ => None,
        }
    }
}

impl From<PackagePathError> for DownloadError {
    fn from(error: PackagePathError) -> Self {
        Self::InvalidChecksum(error)
    }
}

impl From<std::io::Error> for DownloadError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

impl From<HttpClientError> for DownloadError {
    fn from(error: HttpClientError) -> Self {
        Self::Http(error.to_string())
    }
}

impl From<std::str::Utf8Error> for DownloadError {
    fn from(error: std::str::Utf8Error) -> Self {
        Self::InvalidUtf8(error.to_string())
    }
}

impl From<url::ParseError> for DownloadError {
    fn from(error: url::ParseError) -> Self {
        Self::InvalidUrl(error.to_string())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteArtifact {
    pub url: String,
    pub sha256: Sha256Digest,
}

impl Sha256Digest {
    pub fn from_manifest(url: &str, filename: &str, max_bytes: u64) -> Result<Self, DownloadError> {
        let req = HttpClientRequest::get(RemoteArtifact::checked_url(url)?);
        let response = RemoteArtifact::client()?.send(req)?;
        if !response.status().is_success() {
            return Err(DownloadError::HttpStatus(response.status().as_u16()));
        }
        let limit = usize::try_from(max_bytes).unwrap_or(usize::MAX);
        let bytes = response.read_bounded(limit, "checksum manifest")?;
        for line in std::str::from_utf8(&bytes)?.lines() {
            let mut fields = line.split_whitespace();
            if let (Some(digest), Some(name)) = (fields.next(), fields.next())
                && name.trim_start_matches('*') == filename
            {
                return Ok(Self::parse(digest)?);
            }
        }
        Err(DownloadError::ChecksumNotFound(filename.to_string()))
    }
}

impl RemoteArtifact {
    pub fn new(url: impl Into<String>, sha256: Sha256Digest) -> Self {
        Self {
            url: url.into(),
            sha256,
        }
    }

    pub fn download_to_with_cancel(
        &self,
        destination: &Path,
        max_bytes: u64,
        progress: impl FnMut(u64, Option<u64>),
        is_canceled: impl Fn() -> bool,
    ) -> Result<(), DownloadError> {
        Self::transfer_to(
            &self.url,
            destination,
            max_bytes,
            Some(&self.sha256),
            progress,
            is_canceled,
        )
    }

    pub fn fetch_unverified_to(
        url: &str,
        destination: &Path,
        max_bytes: u64,
        progress: impl FnMut(u64, Option<u64>),
        is_canceled: impl Fn() -> bool,
    ) -> Result<(), DownloadError> {
        Self::transfer_to(url, destination, max_bytes, None, progress, is_canceled)
    }

    fn transfer_to(
        url: &str,
        destination: &Path,
        max_bytes: u64,
        expected_sha256: Option<&Sha256Digest>,
        mut progress: impl FnMut(u64, Option<u64>),
        is_canceled: impl Fn() -> bool,
    ) -> Result<(), DownloadError> {
        if is_canceled() {
            return Err(DownloadError::Canceled);
        }
        let url = Self::checked_url(url)?;
        let mut response = Self::client()?.send(HttpClientRequest::get(url))?;
        if !response.status().is_success() {
            return Err(DownloadError::HttpStatus(response.status().as_u16()));
        }
        let total = response.content_length();
        if total.is_some_and(|total| total > max_bytes) {
            return Err(DownloadError::SizeLimitExceeded { max_bytes });
        }
        let parent = destination
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        std::fs::create_dir_all(parent)?;
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        let mut buffer = [0u8; 8192];
        let mut downloaded = 0u64;
        let mut hasher = expected_sha256.map(|_| Sha256::new());
        loop {
            if is_canceled() {
                return Err(DownloadError::Canceled);
            }
            let count = response.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            downloaded = downloaded
                .checked_add(count as u64)
                .ok_or(DownloadError::SizeOverflow)?;
            if downloaded > max_bytes {
                return Err(DownloadError::SizeLimitExceeded { max_bytes });
            }
            file.write_all(&buffer[..count])?;
            if let Some(hasher) = &mut hasher {
                hasher.update(&buffer[..count]);
            }
            progress(downloaded, total);
        }
        if let (Some(expected), Some(hasher)) = (expected_sha256, hasher) {
            let actual: String = hasher
                .finalize()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            if actual != expected.as_str() {
                return Err(DownloadError::ChecksumMismatch {
                    expected: expected.as_str().to_string(),
                    actual,
                });
            }
        }
        file.flush()?;
        file.as_file().sync_all()?;
        if is_canceled() {
            return Err(DownloadError::Canceled);
        }
        file.persist(destination)
            .map_err(|error| DownloadError::Io(error.error.to_string()))?;
        Ok(())
    }

    fn client() -> Result<HttpClient, DownloadError> {
        let cfg = HttpClientConfig {
            connect_timeout: Duration::from_secs(15),
            timeout: Duration::from_secs(600),
            user_agent: Some(concat!("vmux/", env!("CARGO_PKG_VERSION")).into()),
            redirect: RedirectPolicy::Custom(Arc::new(|previous, next| {
                if previous.len() >= 5 {
                    return Err("too many redirects".into());
                }
                let allow_loopback = cfg!(any(test, feature = "test-loopback"))
                    && !previous.iter().any(|url| url.scheme() == "https");
                if Self::trusted_url_for(next, allow_loopback) {
                    Ok(true)
                } else {
                    Err("redirect URL must use HTTPS".into())
                }
            })),
            ..Default::default()
        };
        Ok(HttpClient::new(cfg)?)
    }

    fn checked_url(url: &str) -> Result<url::Url, DownloadError> {
        let url = url::Url::parse(url)?;
        Self::trusted_url(&url)
            .then_some(url)
            .ok_or(DownloadError::UntrustedUrl)
    }

    fn trusted_url(url: &url::Url) -> bool {
        Self::trusted_url_for(url, cfg!(any(test, feature = "test-loopback")))
    }

    fn trusted_url_for(url: &url::Url, allow_loopback_http: bool) -> bool {
        if url.scheme() == "https" {
            return true;
        }
        if !allow_loopback_http {
            return false;
        }
        let loopback = url.host_str().is_some_and(|host| {
            host.eq_ignore_ascii_case("localhost")
                || host
                    .parse::<std::net::IpAddr>()
                    .is_ok_and(|address| address.is_loopback())
        });
        url.scheme() == "http" && loopback
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    impl RemoteArtifact {
        fn serve_once(body: &'static [u8]) -> String {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            std::thread::spawn(move || {
                if let Ok((mut stream, _)) = listener.accept() {
                    let mut req = [0u8; 1024];
                    let _ = stream.read(&mut req);
                    let header =
                        format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len());
                    let _ = stream.write_all(header.as_bytes());
                    let _ = stream.write_all(body);
                }
            });
            format!("http://{addr}/file")
        }
    }

    #[test]
    fn downloads_and_hashes() {
        let url = RemoteArtifact::serve_once(b"hello vmux lsp");
        let tmp = vmux_test::TestTempDir::new("vmux-artifact-download").unwrap();
        let dest = tmp.path().join("out.bin");
        let mut last = 0u64;
        let digest =
            Sha256Digest::parse("ed16a0c68a7df1e55597fcb7c884140ce292def6116cbaab1fc05045433494b9")
                .unwrap();
        RemoteArtifact::new(url, digest)
            .download_to_with_cancel(&dest, 1024, |downloaded, _| last = downloaded, || false)
            .unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"hello vmux lsp");
        assert_eq!(last, 14);
    }

    #[test]
    fn oversized_and_mismatched_downloads_are_not_activated() {
        let tmp = vmux_test::TestTempDir::new("vmux-artifact-download").unwrap();
        let dest = tmp.path().join("out.bin");
        let digest =
            Sha256Digest::parse("0000000000000000000000000000000000000000000000000000000000000000")
                .unwrap();
        assert!(
            RemoteArtifact::new(RemoteArtifact::serve_once(b"too large"), digest.clone())
                .download_to_with_cancel(&dest, 3, |_, _| {}, || false)
                .is_err()
        );
        assert!(!dest.exists());
        assert!(
            RemoteArtifact::new(RemoteArtifact::serve_once(b"wrong"), digest)
                .download_to_with_cancel(&dest, 1024, |_, _| {}, || false)
                .is_err()
        );
        assert!(!dest.exists());
    }

    #[test]
    fn bounded_responses_reject_declared_overflow() {
        let url = url::Url::parse(&RemoteArtifact::serve_once(b"oversized")).unwrap();
        let declared = RemoteArtifact::client()
            .unwrap()
            .send(HttpClientRequest::get(url))
            .unwrap();
        assert!(declared.read_bounded(3, "response").is_err());
    }

    #[test]
    fn parses_bounded_checksum_manifest() {
        let filename = "package.tar.gz";
        let hash = "ed16a0c68a7df1e55597fcb7c884140ce292def6116cbaab1fc05045433494b9";
        let body = format!("{hash}  {filename}\n").into_bytes().leak();
        let digest =
            Sha256Digest::from_manifest(&RemoteArtifact::serve_once(body), filename, 1024).unwrap();
        assert_eq!(digest.as_str(), hash);
    }

    #[test]
    fn download_urls_allow_https_and_loopback_http_only() {
        assert!(RemoteArtifact::checked_url("https://example.com/file").is_ok());
        assert!(RemoteArtifact::checked_url("http://127.0.0.1/file").is_ok());
        assert!(RemoteArtifact::checked_url("http://localhost/file").is_ok());
        assert!(RemoteArtifact::checked_url("http://example.com/file").is_err());
        assert!(RemoteArtifact::checked_url("file:///tmp/file").is_err());
    }

    #[test]
    fn production_policy_rejects_loopback_http_and_https_downgrade_redirects() {
        let https = url::Url::parse("https://example.com/file").unwrap();
        let https_cdn = url::Url::parse("https://cdn.example.com/file").unwrap();
        let loopback_ip = url::Url::parse("http://127.0.0.1/file").unwrap();
        let loopback_host = url::Url::parse("http://localhost/file").unwrap();
        let plain = url::Url::parse("http://example.com/file").unwrap();

        assert!(RemoteArtifact::trusted_url_for(&https, false));
        assert!(!RemoteArtifact::trusted_url_for(&loopback_ip, false));
        assert!(!RemoteArtifact::trusted_url_for(&loopback_host, false));
        assert!(!RemoteArtifact::trusted_url_for(&plain, false));
        assert!(RemoteArtifact::trusted_url_for(&https_cdn, false));
        assert!(RemoteArtifact::trusted_url_for(&loopback_ip, true));
        assert!(RemoteArtifact::trusted_url_for(&loopback_host, true));
        assert!(!RemoteArtifact::trusted_url_for(&plain, true));
    }

    #[test]
    fn unverified_fetch_enforces_https_bounds_and_cancellation() {
        let tmp = vmux_test::TestTempDir::new("vmux-artifact-download").unwrap();
        let dest = tmp.path().join("ext.crx");
        assert!(
            RemoteArtifact::fetch_unverified_to(
                "http://example.com/ext.crx",
                &dest,
                1024,
                |_, _| {},
                || false,
            )
            .is_err()
        );
        assert!(
            RemoteArtifact::fetch_unverified_to(
                &RemoteArtifact::serve_once(b"payload"),
                &dest,
                1024,
                |_, _| {},
                || true,
            )
            .is_err()
        );
        assert!(!dest.exists());
        RemoteArtifact::fetch_unverified_to(
            &RemoteArtifact::serve_once(b"payload"),
            &dest,
            1024,
            |_, _| {},
            || false,
        )
        .unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"payload");
    }
}
