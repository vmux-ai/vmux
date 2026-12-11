use std::collections::HashMap;
use std::io::Read;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use vmux_ecs::profile::ProfilePaths;
use vmux_job::blocking::BlockingPool;
use vmux_page::AssetReply;
use vmux_path::{AtomicFile, BoundedFile};

const MAX_FAVICON_BYTES: usize = 128 * 1024;
const FAVICON_WORKER_COUNT: usize = 2;
const FAVICON_QUEUE_CAPACITY: usize = 64;
const PNG_MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

static FAVICON_POOL: LazyLock<BlockingPool> = LazyLock::new(|| {
    BlockingPool::new("vmux-favicon", FAVICON_WORKER_COUNT, FAVICON_QUEUE_CAPACITY)
});

static FAVICON_IN_FLIGHT: LazyLock<Mutex<HashMap<String, Vec<AssetReply>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

static FAVICON_CLIENT: LazyLock<Option<reqwest::blocking::Client>> = LazyLock::new(|| {
    reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(3))
        .timeout(Duration::from_secs(5))
        .user_agent(concat!("Vmux/", env!("CARGO_PKG_VERSION")))
        .build()
        .ok()
});

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct FaviconProxyRequest {
    host: String,
}

impl FaviconProxyRequest {
    pub(super) fn parse(request_url: &str) -> Result<Option<Self>, &'static str> {
        let parsed = url::Url::parse(request_url).map_err(|_| "favicon URL is invalid")?;
        if parsed.scheme() != "vmux" || parsed.host_str() != Some("favicon") {
            return Ok(None);
        }
        let path = parsed.path().trim_start_matches('/');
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
        Ok(Some(Self { host }))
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

    fn upstream_url(&self) -> String {
        format!(
            "https://www.google.com/s2/favicons?domain={}&sz=64",
            self.host
        )
    }

    fn cache_path(&self) -> PathBuf {
        ProfilePaths::current()
            .shared_data()
            .join("cache")
            .join("favicons")
            .join(format!("{}.png", self.host))
    }

    fn is_offline_test() -> bool {
        let is_test = std::env::var_os("VMUX_TEST").is_some_and(|v| v == "1");
        let is_demo = std::env::var_os("VMUX_DEMO_ISOLATED").is_some_and(|v| v == "1");
        is_test && !is_demo
    }

    fn load_or_fetch(&self) -> Option<Vec<u8>> {
        let cache = self.cache_path();
        if let Ok(cached) = BoundedFile::read_regular(&cache, MAX_FAVICON_BYTES as u64)
            && cached.starts_with(PNG_MAGIC)
        {
            return Some(cached);
        }
        if Self::is_offline_test() {
            return None;
        }
        let client = FAVICON_CLIENT.as_ref()?;
        let response = client.get(self.upstream_url()).send().ok()?;
        if !response.status().is_success() {
            return None;
        }
        let mut bytes = Vec::new();
        response
            .take(MAX_FAVICON_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() > MAX_FAVICON_BYTES || !bytes.starts_with(PNG_MAGIC) {
            return None;
        }
        let _ = AtomicFile::write(&cache, &bytes);
        Some(bytes)
    }

    pub(super) fn fetch(self, reply: AssetReply) {
        let should_enqueue = {
            let mut in_flight = FAVICON_IN_FLIGHT.lock().unwrap_or_else(|e| e.into_inner());
            let entry = in_flight.entry(self.host.clone()).or_default();
            let first = entry.is_empty();
            entry.push(reply);
            first
        };
        if !should_enqueue {
            return;
        }
        let host = self.host.clone();
        if let Some(task) = FAVICON_POOL.spawn(None, move || {
            let bytes = self.load_or_fetch();
            let waiters = FAVICON_IN_FLIGHT
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&self.host)
                .unwrap_or_default();
            for waiter in waiters {
                match &bytes {
                    Some(data) => waiter.respond(200, "image/png", data.clone()),
                    None => waiter.respond(404, "text/plain", Vec::new()),
                }
            }
        }) {
            std::mem::forget(task);
        } else {
            let waiters = FAVICON_IN_FLIGHT
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&host)
                .unwrap_or_default();
            for waiter in waiters {
                waiter.respond(404, "text/plain", Vec::new());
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
            req.upstream_url(),
            "https://www.google.com/s2/favicons?domain=github.com&sz=64"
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
}
