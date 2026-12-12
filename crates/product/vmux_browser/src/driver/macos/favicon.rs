use std::collections::HashMap;
use std::io::Read;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use vmux_ecs::profile::ProfilePaths;
use vmux_job::blocking::BlockingPool;
use vmux_path::{AtomicFile, BoundedFile};
use vmux_ui::favicon::FaviconSource;

pub(crate) type ProxyReply = Box<dyn FnOnce(u16, &'static str, Vec<u8>) + Send>;

const MAX_FAVICON_BYTES: usize = 128 * 1024;
const MAX_REDIRECTS: usize = 5;
const FAVICON_WORKER_COUNT: usize = 2;
const FAVICON_QUEUE_CAPACITY: usize = 64;
const PNG_MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
const ICO_MAGIC: &[u8; 4] = b"\x00\x00\x01\x00";
const JPEG_MAGIC: &[u8; 3] = b"\xff\xd8\xff";

static FAVICON_POOL: LazyLock<BlockingPool> = LazyLock::new(|| {
    BlockingPool::new("vmux-favicon", FAVICON_WORKER_COUNT, FAVICON_QUEUE_CAPACITY)
});

static FAVICON_IN_FLIGHT: LazyLock<Mutex<HashMap<String, Vec<ProxyReply>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

static FAVICON_CLIENT: LazyLock<Option<reqwest::blocking::Client>> = LazyLock::new(|| {
    let policy = reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= MAX_REDIRECTS {
            return attempt.stop();
        }
        let next = attempt.url();
        let allowed = matches!(next.scheme(), "http" | "https")
            && next.username().is_empty()
            && next.password().is_none()
            && next
                .host_str()
                .is_some_and(|h| FaviconProxyRequest::is_public_dns_host(&h.to_ascii_lowercase()));
        if allowed {
            attempt.follow()
        } else {
            attempt.stop()
        }
    });
    reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(3))
        .timeout(Duration::from_secs(5))
        .redirect(policy)
        .user_agent(concat!("Vmux/", env!("CARGO_PKG_VERSION")))
        .build()
        .ok()
});

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FaviconProxyRequest {
    original_url: Option<String>,
    host: String,
    cache_key: String,
}

impl FaviconProxyRequest {
    pub(crate) fn parse(request_url: &str) -> Result<Option<Self>, &'static str> {
        let parsed = url::Url::parse(request_url).map_err(|_| "favicon URL is invalid")?;
        if parsed.scheme() != "vmux" || parsed.host_str() != Some("favicon") {
            return Ok(None);
        }
        let path = parsed.path().trim_start_matches('/');
        if let Some(encoded) = path.strip_prefix("url/") {
            let decoded =
                FaviconSource::decode_proxy_url(encoded).ok_or("favicon URL payload is invalid")?;
            let target = url::Url::parse(&decoded).map_err(|_| "favicon target URL is invalid")?;
            if !matches!(target.scheme(), "http" | "https")
                || !target.username().is_empty()
                || target.password().is_some()
            {
                return Err("favicon target URL is rejected");
            }
            let host = target
                .host_str()
                .ok_or("favicon target host is missing")?
                .to_ascii_lowercase();
            if !Self::is_public_dns_host(&host) {
                return Err("favicon target host is invalid");
            }
            let digest = FaviconSource::url_digest(&decoded);
            return Ok(Some(Self {
                original_url: Some(decoded),
                host,
                cache_key: format!("url-{digest}"),
            }));
        }
        let Some(rest) = path.strip_prefix("host/") else {
            return Err("favicon path is invalid");
        };
        let Some(raw_host) = rest.strip_suffix(".png") else {
            return Err("favicon must end with .png");
        };
        let host = raw_host.to_ascii_lowercase();
        if !Self::is_public_dns_host(&host) {
            return Err("favicon host is invalid");
        }
        Ok(Some(Self {
            original_url: None,
            cache_key: format!("host-{host}"),
            host,
        }))
    }

    fn is_public_dns_host(host: &str) -> bool {
        if host.is_empty()
            || host.len() > 253
            || !host.contains('.')
            || host.contains("..")
            || host.starts_with('.')
            || host.ends_with('.')
            || host.ends_with(".local")
            || host.ends_with(".internal")
            || host.ends_with(".localhost")
            || host.parse::<std::net::Ipv4Addr>().is_ok()
        {
            return false;
        }
        host.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.'))
    }

    fn detect_mime(bytes: &[u8]) -> Option<&'static str> {
        if bytes.starts_with(PNG_MAGIC) {
            return Some("image/png");
        }
        if bytes.starts_with(ICO_MAGIC) {
            return Some("image/x-icon");
        }
        if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
            return Some("image/gif");
        }
        if bytes.starts_with(JPEG_MAGIC) {
            return Some("image/jpeg");
        }
        if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
            return Some("image/webp");
        }
        let text = std::str::from_utf8(bytes).ok()?.trim_start();
        let lower = text.to_ascii_lowercase();
        let is_svg =
            (lower.starts_with("<svg") || lower.starts_with("<?xml")) && lower.contains("<svg");
        let is_unsafe = lower.contains("<script")
            || lower.contains("javascript:")
            || lower.contains("<foreignobject")
            || lower.contains("onload=")
            || lower.contains("onerror=");
        (is_svg && !is_unsafe).then_some("image/svg+xml")
    }

    fn candidate_urls(&self) -> Vec<String> {
        let mut urls = Vec::with_capacity(3);
        if let Some(original) = &self.original_url {
            urls.push(original.clone());
        }
        let site_ico = format!("https://{}/favicon.ico", self.host);
        if !urls.iter().any(|u| u == &site_ico) {
            urls.push(site_ico);
        }
        urls.push(format!(
            "https://www.google.com/s2/favicons?domain={}&sz=64",
            self.host
        ));
        urls
    }

    fn cache_path(&self) -> PathBuf {
        ProfilePaths::current()
            .shared_data()
            .join("cache")
            .join("favicons")
            .join(format!("{}.bin", self.cache_key))
    }

    fn is_offline_test() -> bool {
        let is_test = std::env::var_os("VMUX_TEST").is_some_and(|v| v == "1");
        let is_demo = std::env::var_os("VMUX_DEMO_ISOLATED").is_some_and(|v| v == "1");
        is_test && !is_demo
    }

    fn fetch_candidate(
        client: &reqwest::blocking::Client,
        url: &str,
    ) -> Option<(Vec<u8>, &'static str)> {
        let response = client.get(url).send().ok()?;
        if !response.status().is_success() {
            return None;
        }
        let mut bytes = Vec::new();
        response
            .take(MAX_FAVICON_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() > MAX_FAVICON_BYTES {
            return None;
        }
        let mime = Self::detect_mime(&bytes)?;
        Some((bytes, mime))
    }

    fn load_or_fetch(&self) -> Option<(Vec<u8>, &'static str)> {
        let cache = self.cache_path();
        if let Ok(cached) = BoundedFile::read_regular(&cache, MAX_FAVICON_BYTES as u64)
            && let Some(mime) = Self::detect_mime(&cached)
        {
            return Some((cached, mime));
        }
        if Self::is_offline_test() {
            return None;
        }
        let client = FAVICON_CLIENT.as_ref()?;
        for candidate in self.candidate_urls() {
            if let Some((bytes, mime)) = Self::fetch_candidate(client, &candidate) {
                let _ = AtomicFile::write(&cache, &bytes);
                return Some((bytes, mime));
            }
        }
        None
    }

    pub(crate) fn fetch(self, reply: ProxyReply) {
        let should_enqueue = {
            let mut in_flight = FAVICON_IN_FLIGHT.lock().unwrap_or_else(|e| e.into_inner());
            let entry = in_flight.entry(self.cache_key.clone()).or_default();
            let first = entry.is_empty();
            entry.push(reply);
            first
        };
        if !should_enqueue {
            return;
        }
        let key = self.cache_key.clone();
        if let Some(task) = FAVICON_POOL.spawn(None, move || {
            let result = self.load_or_fetch();
            let waiters = FAVICON_IN_FLIGHT
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&self.cache_key)
                .unwrap_or_default();
            for waiter in waiters {
                match &result {
                    Some((data, mime)) => waiter(200, mime, data.clone()),
                    None => waiter(404, "text/plain", Vec::new()),
                }
            }
        }) {
            std::mem::forget(task);
        } else {
            let waiters = FAVICON_IN_FLIGHT
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&key)
                .unwrap_or_default();
            for waiter in waiters {
                waiter(404, "text/plain", Vec::new());
            }
        }
    }

    pub(crate) fn handle_cef(url: &str, responser: bevy_cef::core::prelude::Responser) -> bool {
        match Self::parse(url) {
            Ok(Some(request)) => {
                request.fetch(Box::new(move |status, mime, data| {
                    let _ = responser
                        .0
                        .send_blocking(bevy_cef::core::prelude::CefResponse {
                            mime_type: mime.to_string(),
                            status_code: u32::from(status),
                            data,
                        });
                }));
                true
            }
            Ok(None) => false,
            Err(error) => {
                bevy::log::error!("favicon proxy asset rejected url={url}: {error}");
                let _ = responser
                    .0
                    .send_blocking(bevy_cef::core::prelude::CefResponse {
                        mime_type: "text/plain".to_string(),
                        status_code: 400,
                        data: error.as_bytes().to_vec(),
                    });
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_public_dns_favicon_hosts_and_rejects_private_or_malformed() {
        let req = FaviconProxyRequest::parse("vmux://favicon/host/github.com.png")
            .unwrap()
            .unwrap();
        assert_eq!(req.host, "github.com");
        assert_eq!(
            req.candidate_urls(),
            vec![
                "https://github.com/favicon.ico",
                "https://www.google.com/s2/favicons?domain=github.com&sz=64",
            ]
        );
        assert_eq!(
            FaviconProxyRequest::parse("vmux://history/assets/favicons/history.svg").unwrap(),
            None
        );
        assert!(FaviconProxyRequest::parse("vmux://favicon/host/127.0.0.1.png").is_err());
        assert!(FaviconProxyRequest::parse("vmux://favicon/host/localhost.png").is_err());
        assert!(FaviconProxyRequest::parse("vmux://favicon/host/foo.local.png").is_err());
        assert!(FaviconProxyRequest::parse("vmux://favicon/host/a..b.com.png").is_err());
        assert!(FaviconProxyRequest::parse("vmux://favicon/host/github.com.svg").is_err());
    }

    #[test]
    fn parses_original_favicon_url_and_prioritizes_site_icon_before_fallback() {
        let proxy_url = FaviconSource::resolve(
            "https://en.wikipedia.org/static/favicon/wikipedia.ico",
            "https://en.wikipedia.org/wiki/Kyoto",
        )
        .unwrap();
        let req = FaviconProxyRequest::parse(&proxy_url).unwrap().unwrap();
        assert_eq!(req.host, "en.wikipedia.org");
        assert_eq!(
            req.candidate_urls(),
            vec![
                "https://en.wikipedia.org/static/favicon/wikipedia.ico",
                "https://en.wikipedia.org/favicon.ico",
                "https://www.google.com/s2/favicons?domain=en.wikipedia.org&sz=64",
            ]
        );
        assert!(FaviconProxyRequest::parse("vmux://favicon/url/not_valid_base64!!!").is_err());
        assert!(FaviconProxyRequest::parse("vmux://favicon/url/").is_err());
    }

    #[test]
    fn detects_valid_favicon_mimes_and_rejects_html_or_scripted_svg() {
        assert_eq!(
            FaviconProxyRequest::detect_mime(PNG_MAGIC),
            Some("image/png")
        );
        assert_eq!(
            FaviconProxyRequest::detect_mime(ICO_MAGIC),
            Some("image/x-icon")
        );
        assert_eq!(
            FaviconProxyRequest::detect_mime(b"GIF89a..."),
            Some("image/gif")
        );
        assert_eq!(
            FaviconProxyRequest::detect_mime(JPEG_MAGIC),
            Some("image/jpeg")
        );
        assert_eq!(
            FaviconProxyRequest::detect_mime(b"RIFF\x00\x00\x00\x00WEBP"),
            Some("image/webp")
        );
        assert_eq!(
            FaviconProxyRequest::detect_mime(b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>"),
            Some("image/svg+xml")
        );
        assert_eq!(FaviconProxyRequest::detect_mime(b"<html>404</html>"), None);
        assert_eq!(
            FaviconProxyRequest::detect_mime(b"<svg><script>alert(1)</script></svg>"),
            None
        );
        assert_eq!(
            FaviconProxyRequest::detect_mime(b"<svg onload=\"alert(1)\"/>"),
            None
        );
    }
}
