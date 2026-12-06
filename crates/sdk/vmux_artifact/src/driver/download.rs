use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::package_path::Sha256Digest;

pub const PACKAGE_MAX_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteArtifact {
    pub url: String,
    pub sha256: Sha256Digest,
}

impl Sha256Digest {
    pub fn from_manifest(url: &str, filename: &str, max_bytes: u64) -> Result<Self, String> {
        let url = RemoteArtifact::checked_url(url)?;
        let response = RemoteArtifact::client()?
            .get(url)
            .send()
            .map_err(|error| error.to_string())?;
        if !response.status().is_success() {
            return Err(format!("http {}", response.status()));
        }
        let bytes = RemoteArtifact::read_bounded(response, max_bytes, "checksum manifest")?;
        let text = std::str::from_utf8(&bytes).map_err(|error| error.to_string())?;
        for line in text.lines() {
            let mut fields = line.split_whitespace();
            let Some(digest) = fields.next() else {
                continue;
            };
            let Some(name) = fields.next() else {
                continue;
            };
            if name.trim_start_matches('*') == filename {
                return Self::parse(digest);
            }
        }
        Err(format!("checksum not found for {filename}"))
    }
}

impl RemoteArtifact {
    pub fn new(url: impl Into<String>, sha256: Sha256Digest) -> Self {
        Self {
            url: url.into(),
            sha256,
        }
    }

    #[cfg(feature = "jobs")]
    pub fn download_to(
        &self,
        destination: &Path,
        max_bytes: u64,
        progress: impl FnMut(u64, Option<u64>),
    ) -> Result<(), String> {
        self.download_to_with_cancel(
            destination,
            max_bytes,
            progress,
            vmux_job::BlockingCancellation::canceled,
        )
    }

    pub fn download_to_with_cancel(
        &self,
        destination: &Path,
        max_bytes: u64,
        progress: impl FnMut(u64, Option<u64>),
        is_canceled: impl Fn() -> bool,
    ) -> Result<(), String> {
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
    ) -> Result<(), String> {
        Self::transfer_to(url, destination, max_bytes, None, progress, is_canceled)
    }

    fn transfer_to(
        url: &str,
        destination: &Path,
        max_bytes: u64,
        expected_sha256: Option<&Sha256Digest>,
        mut progress: impl FnMut(u64, Option<u64>),
        is_canceled: impl Fn() -> bool,
    ) -> Result<(), String> {
        if is_canceled() {
            return Err("download canceled".into());
        }
        let url = Self::checked_url(url)?;
        let mut response = Self::client()?
            .get(url)
            .send()
            .map_err(|error| error.to_string())?;
        if !response.status().is_success() {
            return Err(format!("http {}", response.status()));
        }
        let total = response.content_length();
        if total.is_some_and(|total| total > max_bytes) {
            return Err(format!("download exceeds {max_bytes} bytes"));
        }
        let parent = destination
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        let mut file =
            tempfile::NamedTempFile::new_in(parent).map_err(|error| error.to_string())?;
        let mut buffer = [0u8; 8192];
        let mut downloaded = 0u64;
        let mut hasher = expected_sha256.map(|_| Sha256::new());
        loop {
            if is_canceled() {
                return Err("download canceled".into());
            }
            let count = response
                .read(&mut buffer)
                .map_err(|error| error.to_string())?;
            if count == 0 {
                break;
            }
            downloaded = downloaded
                .checked_add(count as u64)
                .ok_or_else(|| "download size overflow".to_string())?;
            if downloaded > max_bytes {
                return Err(format!("download exceeds {max_bytes} bytes"));
            }
            file.write_all(&buffer[..count])
                .map_err(|error| error.to_string())?;
            if let Some(hasher) = &mut hasher {
                hasher.update(&buffer[..count]);
            }
            progress(downloaded, total);
        }
        if let (Some(expected), Some(hasher)) = (expected_sha256, hasher) {
            let actual = hasher
                .finalize()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>();
            if actual != expected.as_str() {
                return Err(format!(
                    "SHA-256 mismatch: expected {}, got {actual}",
                    expected.as_str()
                ));
            }
        }
        file.flush().map_err(|error| error.to_string())?;
        file.as_file()
            .sync_all()
            .map_err(|error| error.to_string())?;
        if is_canceled() {
            return Err("download canceled".into());
        }
        file.persist(destination)
            .map_err(|error| error.error.to_string())?;
        Ok(())
    }

    fn read_bounded(
        response: reqwest::blocking::Response,
        max_bytes: u64,
        subject: &str,
    ) -> Result<Vec<u8>, String> {
        if response
            .content_length()
            .is_some_and(|length| length > max_bytes)
        {
            return Err(format!("{subject} exceeds {max_bytes} bytes"));
        }
        let mut bytes = Vec::new();
        response
            .take(max_bytes.saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        if bytes.len() as u64 > max_bytes {
            return Err(format!("{subject} exceeds {max_bytes} bytes"));
        }
        Ok(bytes)
    }

    fn client() -> Result<reqwest::blocking::Client, String> {
        reqwest::blocking::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(600))
            .redirect(reqwest::redirect::Policy::custom(|attempt| {
                if attempt.previous().len() >= 5 {
                    return attempt.error("too many redirects");
                }
                if Self::trusted_redirect(attempt.previous(), attempt.url()) {
                    attempt.follow()
                } else {
                    attempt.error("redirect URL must use HTTPS")
                }
            }))
            .user_agent(concat!("vmux/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|error| error.to_string())
    }

    fn checked_url(url: &str) -> Result<url::Url, String> {
        let url = url::Url::parse(url).map_err(|error| error.to_string())?;
        Self::trusted_url(&url)
            .then_some(url)
            .ok_or_else(|| "download URL must use HTTPS".to_string())
    }

    fn trusted_url(url: &url::Url) -> bool {
        Self::trusted_url_for(url, cfg!(test))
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

    fn trusted_redirect(previous: &[url::Url], next: &url::Url) -> bool {
        if previous.iter().any(|url| url.scheme() == "https") {
            return Self::trusted_url_for(next, false);
        }
        Self::trusted_url(next)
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
        let tmp = tempfile::tempdir().unwrap();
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
        let tmp = tempfile::tempdir().unwrap();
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
        let declared = RemoteArtifact::client()
            .unwrap()
            .get(RemoteArtifact::serve_once(b"oversized"))
            .send()
            .unwrap();
        assert!(RemoteArtifact::read_bounded(declared, 3, "response").is_err());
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
        assert!(!RemoteArtifact::trusted_redirect(
            std::slice::from_ref(&https),
            &loopback_ip
        ));
        assert!(!RemoteArtifact::trusted_redirect(
            std::slice::from_ref(&https),
            &loopback_host
        ));
        assert!(!RemoteArtifact::trusted_redirect(
            std::slice::from_ref(&https),
            &plain
        ));
        assert!(RemoteArtifact::trusted_redirect(&[https], &https_cdn));
    }

    #[test]
    fn unverified_fetch_enforces_https_bounds_and_cancellation() {
        let tmp = tempfile::tempdir().unwrap();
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
