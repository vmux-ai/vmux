use std::error::Error;
use std::fmt;
use std::fs;
use std::io::{self, Read, Write};
use std::net::IpAddr;
use std::path::Path;
use std::str::{self, Utf8Error};
use std::sync::Arc;
use std::time::Duration;

use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;
use url::{ParseError, Url};
use vmux_http::client::{
    BoundedResponse, Client, ClientConfig, ClientRequest, ClientResponse, HttpClientError,
    RedirectPolicy,
};

use crate::installer::package_path::{PackagePathError, Sha256Digest};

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

impl Error for DownloadError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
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

impl From<io::Error> for DownloadError {
    fn from(error: io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

impl From<HttpClientError> for DownloadError {
    fn from(error: HttpClientError) -> Self {
        Self::Http(error.to_string())
    }
}

impl From<Utf8Error> for DownloadError {
    fn from(error: Utf8Error) -> Self {
        Self::InvalidUtf8(error.to_string())
    }
}

impl From<ParseError> for DownloadError {
    fn from(error: ParseError) -> Self {
        Self::InvalidUrl(error.to_string())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteArtifact {
    pub url: String,
    pub sha256: Sha256Digest,
}

#[derive(Clone, Copy)]
pub struct ManifestChecksumRequest<'a> {
    pub url: &'a str,
    pub filename: &'a str,
    pub max_bytes: u64,
}

impl TryFrom<ManifestChecksumRequest<'_>> for Sha256Digest {
    type Error = DownloadError;

    fn try_from(request: ManifestChecksumRequest<'_>) -> Result<Self, Self::Error> {
        let req = ClientRequest::from(CheckedDownloadUrl::try_from(request.url)?.0);
        let client = DownloadHttpClient::try_from(())?.0;
        let response = ClientResponse::try_from((&client, req))?;
        if !response.status.is_success() {
            return Err(DownloadError::HttpStatus(response.status.as_u16()));
        }
        let limit = usize::try_from(request.max_bytes).unwrap_or(usize::MAX);
        let bytes = Vec::<u8>::try_from(BoundedResponse(response, limit, "checksum manifest"))?;
        for line in str::from_utf8(&bytes)?.lines() {
            let mut fields = line.split_whitespace();
            if let (Some(digest), Some(name)) = (fields.next(), fields.next())
                && name.trim_start_matches('*') == request.filename
            {
                return Ok(Self::try_from(digest)?);
            }
        }
        Err(DownloadError::ChecksumNotFound(
            request.filename.to_string(),
        ))
    }
}

pub struct ArtifactDownloadRequest<'a, F, C> {
    pub artifact: &'a RemoteArtifact,
    pub destination: &'a Path,
    pub max_bytes: u64,
    pub progress: F,
    pub is_canceled: C,
}

pub struct UnverifiedDownloadRequest<'a, F, C> {
    pub url: &'a str,
    pub destination: &'a Path,
    pub max_bytes: u64,
    pub progress: F,
    pub is_canceled: C,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArtifactDownloaded(pub ());

impl<F, C> TryFrom<ArtifactDownloadRequest<'_, F, C>> for ArtifactDownloaded
where
    F: FnMut(u64, Option<u64>),
    C: Fn() -> bool,
{
    type Error = DownloadError;

    fn try_from(request: ArtifactDownloadRequest<'_, F, C>) -> Result<Self, Self::Error> {
        Self::try_from(TransferRequest {
            url: &request.artifact.url,
            destination: request.destination,
            max_bytes: request.max_bytes,
            expected_sha256: Some(&request.artifact.sha256),
            progress: request.progress,
            is_canceled: request.is_canceled,
        })
    }
}

impl<F, C> TryFrom<UnverifiedDownloadRequest<'_, F, C>> for ArtifactDownloaded
where
    F: FnMut(u64, Option<u64>),
    C: Fn() -> bool,
{
    type Error = DownloadError;

    fn try_from(request: UnverifiedDownloadRequest<'_, F, C>) -> Result<Self, Self::Error> {
        Self::try_from(TransferRequest {
            url: request.url,
            destination: request.destination,
            max_bytes: request.max_bytes,
            expected_sha256: None,
            progress: request.progress,
            is_canceled: request.is_canceled,
        })
    }
}

struct TransferRequest<'a, F, C> {
    url: &'a str,
    destination: &'a Path,
    max_bytes: u64,
    expected_sha256: Option<&'a Sha256Digest>,
    progress: F,
    is_canceled: C,
}

impl<F, C> TryFrom<TransferRequest<'_, F, C>> for ArtifactDownloaded
where
    F: FnMut(u64, Option<u64>),
    C: Fn() -> bool,
{
    type Error = DownloadError;

    fn try_from(mut request: TransferRequest<'_, F, C>) -> Result<Self, Self::Error> {
        if (request.is_canceled)() {
            return Err(DownloadError::Canceled);
        }
        let url = CheckedDownloadUrl::try_from(request.url)?.0;
        let client = DownloadHttpClient::try_from(())?.0;
        let mut response = ClientResponse::try_from((&client, ClientRequest::from(url)))?;
        if !response.status.is_success() {
            return Err(DownloadError::HttpStatus(response.status.as_u16()));
        }
        let total = response.content_length;
        if total.is_some_and(|total| total > request.max_bytes) {
            return Err(DownloadError::SizeLimitExceeded {
                max_bytes: request.max_bytes,
            });
        }
        let parent = request
            .destination
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent)?;
        let mut file = NamedTempFile::new_in(parent)?;
        let mut buffer = [0u8; 8192];
        let mut downloaded = 0u64;
        let mut hasher = request.expected_sha256.map(|_| Sha256::new());
        loop {
            if (request.is_canceled)() {
                return Err(DownloadError::Canceled);
            }
            let count = response.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            downloaded = downloaded
                .checked_add(count as u64)
                .ok_or(DownloadError::SizeOverflow)?;
            if downloaded > request.max_bytes {
                return Err(DownloadError::SizeLimitExceeded {
                    max_bytes: request.max_bytes,
                });
            }
            file.write_all(&buffer[..count])?;
            if let Some(hasher) = &mut hasher {
                hasher.update(&buffer[..count]);
            }
            (request.progress)(downloaded, total);
        }
        if let (Some(expected), Some(hasher)) = (request.expected_sha256, hasher) {
            let actual: String = hasher
                .finalize()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            if actual != expected.as_ref() {
                return Err(DownloadError::ChecksumMismatch {
                    expected: expected.as_ref().to_string(),
                    actual,
                });
            }
        }
        file.flush()?;
        file.as_file().sync_all()?;
        if (request.is_canceled)() {
            return Err(DownloadError::Canceled);
        }
        file.persist(request.destination)
            .map_err(|error| DownloadError::Io(error.error.to_string()))?;
        Ok(Self(()))
    }
}

struct DownloadHttpClient(Client);

impl TryFrom<()> for DownloadHttpClient {
    type Error = DownloadError;

    fn try_from((): ()) -> Result<Self, Self::Error> {
        let cfg = ClientConfig {
            connect_timeout: Duration::from_secs(15),
            timeout: Duration::from_secs(600),
            user_agent: Some(concat!("vmux/", env!("CARGO_PKG_VERSION")).into()),
            redirect: RedirectPolicy::Custom(Arc::new(|previous, next| {
                if previous.len() >= 5 {
                    return Err("too many redirects".into());
                }
                let allow_loopback = cfg!(any(test, feature = "test-loopback"))
                    && !previous.iter().any(|url| url.scheme() == "https");
                if TrustedDownloadUrl::from((next, allow_loopback)).0 {
                    Ok(true)
                } else {
                    Err("redirect URL must use HTTPS".into())
                }
            })),
            ..Default::default()
        };
        Ok(Self(Client::try_from(cfg)?))
    }
}

struct CheckedDownloadUrl(Url);

impl TryFrom<&str> for CheckedDownloadUrl {
    type Error = DownloadError;

    fn try_from(url: &str) -> Result<Self, Self::Error> {
        let url = Url::parse(url)?;
        let allow_loopback = cfg!(any(test, feature = "test-loopback"));
        TrustedDownloadUrl::from((&url, allow_loopback))
            .0
            .then_some(Self(url))
            .ok_or(DownloadError::UntrustedUrl)
    }
}

#[derive(Clone, Copy)]
struct TrustedDownloadUrl(bool);

impl From<(&Url, bool)> for TrustedDownloadUrl {
    fn from((url, allow_loopback_http): (&Url, bool)) -> Self {
        if url.scheme() == "https" {
            return Self(true);
        }
        if !allow_loopback_http {
            return Self(false);
        }
        let loopback = url.host_str().is_some_and(|host| {
            host.eq_ignore_ascii_case("localhost")
                || host
                    .parse::<IpAddr>()
                    .is_ok_and(|address| address.is_loopback())
        });
        Self(url.scheme() == "http" && loopback)
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::thread;

    use vmux_test::TempDir;

    use super::*;

    fn serve_once(body: &'static [u8]) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut req = [0u8; 1024];
                let _ = stream.read(&mut req);
                let header = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len());
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(body);
            }
        });
        format!("http://{addr}/file")
    }

    #[test]
    fn downloads_and_hashes() {
        let url = serve_once(b"hello vmux lsp");
        let tmp = TempDir::new("vmux-os-download").unwrap();
        let dest = tmp.path().join("out.bin");
        let mut last = 0u64;
        let digest = Sha256Digest::try_from(
            "ed16a0c68a7df1e55597fcb7c884140ce292def6116cbaab1fc05045433494b9",
        )
        .unwrap();
        let artifact = RemoteArtifact {
            url,
            sha256: digest,
        };
        ArtifactDownloaded::try_from(ArtifactDownloadRequest {
            artifact: &artifact,
            destination: &dest,
            max_bytes: 1024,
            progress: |downloaded, _| last = downloaded,
            is_canceled: || false,
        })
        .unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b"hello vmux lsp");
        assert_eq!(last, 14);
    }

    #[test]
    fn oversized_and_mismatched_downloads_are_not_activated() {
        let tmp = TempDir::new("vmux-os-download").unwrap();
        let dest = tmp.path().join("out.bin");
        let digest = Sha256Digest::try_from(
            "0000000000000000000000000000000000000000000000000000000000000000",
        )
        .unwrap();
        let large = RemoteArtifact {
            url: serve_once(b"too large"),
            sha256: digest.clone(),
        };
        assert!(
            ArtifactDownloaded::try_from(ArtifactDownloadRequest {
                artifact: &large,
                destination: &dest,
                max_bytes: 3,
                progress: |_, _| {},
                is_canceled: || false,
            })
            .is_err()
        );
        assert!(!dest.exists());
        let wrong = RemoteArtifact {
            url: serve_once(b"wrong"),
            sha256: digest,
        };
        assert!(
            ArtifactDownloaded::try_from(ArtifactDownloadRequest {
                artifact: &wrong,
                destination: &dest,
                max_bytes: 1024,
                progress: |_, _| {},
                is_canceled: || false,
            })
            .is_err()
        );
        assert!(!dest.exists());
    }

    #[test]
    fn bounded_responses_reject_declared_overflow() {
        let url = Url::parse(&serve_once(b"oversized")).unwrap();
        let client = DownloadHttpClient::try_from(()).unwrap().0;
        let declared = ClientResponse::try_from((&client, ClientRequest::from(url))).unwrap();
        assert!(Vec::<u8>::try_from(BoundedResponse(declared, 3, "response")).is_err());
    }

    #[test]
    fn parses_bounded_checksum_manifest() {
        let filename = "package.tar.gz";
        let hash = "ed16a0c68a7df1e55597fcb7c884140ce292def6116cbaab1fc05045433494b9";
        let body = format!("{hash}  {filename}\n").into_bytes().leak();
        let url = serve_once(body);
        let digest = Sha256Digest::try_from(ManifestChecksumRequest {
            url: &url,
            filename,
            max_bytes: 1024,
        })
        .unwrap();
        assert_eq!(digest.as_ref(), hash);
    }

    #[test]
    fn download_urls_allow_https_and_loopback_http_only() {
        assert!(CheckedDownloadUrl::try_from("https://example.com/file").is_ok());
        assert!(CheckedDownloadUrl::try_from("http://127.0.0.1/file").is_ok());
        assert!(CheckedDownloadUrl::try_from("http://localhost/file").is_ok());
        assert!(CheckedDownloadUrl::try_from("http://example.com/file").is_err());
        assert!(CheckedDownloadUrl::try_from("file:///tmp/file").is_err());
    }

    #[test]
    fn production_policy_rejects_loopback_http_and_https_downgrade_redirects() {
        let https = Url::parse("https://example.com/file").unwrap();
        let https_cdn = Url::parse("https://cdn.example.com/file").unwrap();
        let loopback_ip = Url::parse("http://127.0.0.1/file").unwrap();
        let loopback_host = Url::parse("http://localhost/file").unwrap();
        let plain = Url::parse("http://example.com/file").unwrap();

        assert!(TrustedDownloadUrl::from((&https, false)).0);
        assert!(!TrustedDownloadUrl::from((&loopback_ip, false)).0);
        assert!(!TrustedDownloadUrl::from((&loopback_host, false)).0);
        assert!(!TrustedDownloadUrl::from((&plain, false)).0);
        assert!(TrustedDownloadUrl::from((&https_cdn, false)).0);
        assert!(TrustedDownloadUrl::from((&loopback_ip, true)).0);
        assert!(TrustedDownloadUrl::from((&loopback_host, true)).0);
        assert!(!TrustedDownloadUrl::from((&plain, true)).0);
    }

    #[test]
    fn unverified_fetch_enforces_https_bounds_and_cancellation() {
        let tmp = TempDir::new("vmux-os-download").unwrap();
        let dest = tmp.path().join("ext.crx");
        assert!(
            ArtifactDownloaded::try_from(UnverifiedDownloadRequest {
                url: "http://example.com/ext.crx",
                destination: &dest,
                max_bytes: 1024,
                progress: |_, _| {},
                is_canceled: || false,
            })
            .is_err()
        );
        let canceled_url = serve_once(b"payload");
        assert!(
            ArtifactDownloaded::try_from(UnverifiedDownloadRequest {
                url: &canceled_url,
                destination: &dest,
                max_bytes: 1024,
                progress: |_, _| {},
                is_canceled: || true,
            })
            .is_err()
        );
        assert!(!dest.exists());
        let ok_url = serve_once(b"payload");
        ArtifactDownloaded::try_from(UnverifiedDownloadRequest {
            url: &ok_url,
            destination: &dest,
            max_bytes: 1024,
            progress: |_, _| {},
            is_canceled: || false,
        })
        .unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b"payload");
    }
}
