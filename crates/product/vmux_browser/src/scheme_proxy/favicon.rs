use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_cef::core::prelude::{Responser, SchemeResponse};
use vmux_channel::{ChannelReceiver, ChannelSender};
use vmux_ecs::JobWake;
use vmux_http::client::{HttpClient, HttpClientConfig, HttpClientRequest, RedirectPolicy};
use vmux_job::blocking::{BlockingPool, BlockingTask};
use vmux_path::{AtomicFile, BoundedFile};
use vmux_profile::{Paths, SessionEnvironment};
use vmux_ui::favicon::FaviconSource;

const MAX_FAVICON_BYTES: usize = 128 * 1024;
const MAX_REDIRECTS: usize = 5;
const FAVICON_WORKER_COUNT: usize = 2;
const FAVICON_QUEUE_CAPACITY: usize = 64;
const PNG_MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
const ICO_MAGIC: &[u8; 4] = b"\x00\x00\x01\x00";
const JPEG_MAGIC: &[u8; 3] = b"\xff\xd8\xff";

pub(crate) struct FaviconProxyPlugin;

impl Plugin for FaviconProxyPlugin {
    fn build(&self, app: &mut App) {
        let (sender, receiver) = ChannelSender::unbounded();
        let client = HttpClient::new(HttpClientConfig {
            connect_timeout: Duration::from_secs(3),
            timeout: Duration::from_secs(5),
            user_agent: Some(concat!("Vmux/", env!("CARGO_PKG_VERSION")).into()),
            redirect: RedirectPolicy::Custom(Arc::new(|previous, next| {
                if previous.len() >= MAX_REDIRECTS {
                    return Ok(false);
                }
                let allowed = matches!(next.scheme(), "http" | "https")
                    && next.username().is_empty()
                    && next.password().is_none()
                    && next.host_str().is_some_and(|h| {
                        FaviconProxyRequest::is_public_dns_host(&h.to_ascii_lowercase())
                    });
                Ok(allowed)
            })),
            ..Default::default()
        })
        .ok();
        app.insert_resource(FaviconProxySender(sender))
            .insert_resource(FaviconProxyReceiver(receiver.0))
            .insert_resource(FaviconProxyRuntime {
                pool: BlockingPool::new(
                    "vmux-favicon",
                    FAVICON_WORKER_COUNT,
                    FAVICON_QUEUE_CAPACITY,
                ),
                client,
            })
            .add_systems(PostUpdate, (complete, drain).chain());
    }
}

pub(crate) struct FaviconProxyEnvelope {
    pub(crate) request: FaviconProxyRequest,
    pub(crate) responser: Responser,
}

#[derive(Resource, Clone)]
pub(crate) struct FaviconProxySender(pub(crate) ChannelSender<FaviconProxyEnvelope>);

#[derive(Resource)]
struct FaviconProxyReceiver(ChannelReceiver<FaviconProxyEnvelope>);

#[derive(Resource)]
struct FaviconProxyRuntime {
    pool: BlockingPool,
    client: Option<HttpClient>,
}

#[derive(Component)]
struct FaviconInFlight {
    cache_key: String,
    waiters: Vec<Responser>,
    task: BlockingTask<Option<(Vec<u8>, &'static str)>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FaviconProxyRequest {
    original_url: Option<String>,
    host: String,
    cache_key: String,
}

impl FaviconProxyRequest {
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
            || host.parse::<Ipv4Addr>().is_ok()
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

    fn fetch_candidate(client: &HttpClient, url: &str) -> Option<(Vec<u8>, &'static str)> {
        let parsed = url::Url::parse(url).ok()?;
        let response = client.send(HttpClientRequest::get(parsed)).ok()?;
        if !response.status().is_success() {
            return None;
        }
        let bytes = response.read_bounded(MAX_FAVICON_BYTES, "favicon").ok()?;
        let mime = Self::detect_mime(&bytes)?;
        Some((bytes, mime))
    }

    fn load_or_fetch(&self, client: Option<&HttpClient>) -> Option<(Vec<u8>, &'static str)> {
        let paths = Paths::current();
        let cache = paths
            .shared_data()
            .join("cache")
            .join("favicons")
            .join(format!("{}.bin", self.cache_key));
        if let Ok(cached) = BoundedFile::read_regular(&cache, MAX_FAVICON_BYTES as u64)
            && let Some(mime) = Self::detect_mime(&cached)
        {
            return Some((cached, mime));
        }
        if SessionEnvironment::is_test() && paths.isolates_agent_home() {
            return None;
        }
        let client = client?;
        for candidate in self.candidate_urls() {
            if let Some((bytes, mime)) = Self::fetch_candidate(client, &candidate) {
                let _ = AtomicFile::write(&cache, &bytes);
                return Some((bytes, mime));
            }
        }
        None
    }
}

impl FaviconProxyEnvelope {
    pub(crate) fn parse(request_url: &str) -> Result<Option<FaviconProxyRequest>, &'static str> {
        let parsed = url::Url::parse(request_url).map_err(|_| "favicon URL is invalid")?;
        if parsed.scheme() != "vmux" || parsed.host_str() != Some("favicon") {
            return Ok(None);
        }
        let path = parsed.path().trim_start_matches('/');
        if let Some(encoded) = path.strip_prefix("url/") {
            let decoded =
                FaviconSource::parse_proxy_url(encoded).ok_or("favicon URL payload is invalid")?;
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
            if !FaviconProxyRequest::is_public_dns_host(&host) {
                return Err("favicon target host is invalid");
            }
            let digest = FaviconSource::url_digest(&decoded);
            return Ok(Some(FaviconProxyRequest {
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
        if !FaviconProxyRequest::is_public_dns_host(&host) {
            return Err("favicon host is invalid");
        }
        Ok(Some(FaviconProxyRequest {
            original_url: None,
            cache_key: format!("host-{host}"),
            host,
        }))
    }

    pub(crate) fn enqueue(self, sender: &FaviconProxySender) {
        if let Err(error) = sender.0.send(self) {
            let _ = error.into_inner().responser.0.send(SchemeResponse {
                mime_type: "text/plain".to_string(),
                status_code: 404,
                data: Vec::new(),
            });
        }
    }

    pub(crate) fn handle_cef(url: &str, responser: Responser, sender: &FaviconProxySender) -> bool {
        match Self::parse(url) {
            Ok(Some(request)) => {
                Self { request, responser }.enqueue(sender);
                true
            }
            Ok(None) => false,
            Err(error) => {
                bevy_log::error!("favicon proxy asset rejected url={url}: {error}");
                let _ = responser.0.send(SchemeResponse {
                    mime_type: "text/plain".to_string(),
                    status_code: 400,
                    data: error.as_bytes().to_vec(),
                });
                true
            }
        }
    }
}

fn drain(
    receiver: Res<FaviconProxyReceiver>,
    runtime: Res<FaviconProxyRuntime>,
    wake: Option<Res<JobWake>>,
    mut in_flight: Query<&mut FaviconInFlight>,
    mut commands: Commands,
) {
    let mut queued: HashMap<String, (FaviconProxyRequest, Vec<Responser>)> = HashMap::new();
    while let Some(envelope) = receiver.0.try_recv() {
        let mut responser = Some(envelope.responser);
        for mut existing in &mut in_flight {
            if existing.cache_key == envelope.request.cache_key {
                if let Some(responser) = responser.take() {
                    existing.waiters.push(responser);
                }
                break;
            }
        }
        let Some(responser) = responser else {
            continue;
        };
        queued
            .entry(envelope.request.cache_key.clone())
            .or_insert_with(|| (envelope.request, Vec::new()))
            .1
            .push(responser);
    }
    for (cache_key, (request, waiters)) in queued {
        let client = runtime.client.clone();
        let waker = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
        if let Some(task) = runtime
            .pool
            .spawn(waker, move || request.load_or_fetch(client.as_ref()))
        {
            commands.spawn(FaviconInFlight {
                cache_key,
                waiters,
                task,
            });
        } else {
            let response = SchemeResponse {
                mime_type: "text/plain".to_string(),
                status_code: 404,
                data: Vec::new(),
            };
            for waiter in waiters {
                let _ = waiter.0.send(response.clone());
            }
        }
    }
}

fn complete(mut in_flight: Populated<(Entity, &mut FaviconInFlight)>, mut commands: Commands) {
    for (entity, mut entry) in &mut in_flight {
        let result = match entry.task.poll() {
            Some(Ok(result)) => result,
            Some(Err(_)) => None,
            None if entry.task.is_finished() => None,
            None => continue,
        };
        let response = match result {
            Some((data, mime)) => SchemeResponse {
                mime_type: mime.to_string(),
                status_code: 200,
                data,
            },
            None => SchemeResponse {
                mime_type: "text/plain".to_string(),
                status_code: 404,
                data: Vec::new(),
            },
        };
        for waiter in entry.waiters.drain(..) {
            let _ = waiter.0.send(response.clone());
        }
        commands.entity(entity).despawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_public_dns_favicon_hosts_and_rejects_private_or_malformed() {
        let req = FaviconProxyEnvelope::parse("vmux://favicon/host/github.com.png")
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
            FaviconProxyEnvelope::parse("vmux://history/assets/favicons/history.svg").unwrap(),
            None
        );
        assert!(FaviconProxyEnvelope::parse("vmux://favicon/host/127.0.0.1.png").is_err());
        assert!(FaviconProxyEnvelope::parse("vmux://favicon/host/localhost.png").is_err());
        assert!(FaviconProxyEnvelope::parse("vmux://favicon/host/foo.local.png").is_err());
        assert!(FaviconProxyEnvelope::parse("vmux://favicon/host/a..b.com.png").is_err());
        assert!(FaviconProxyEnvelope::parse("vmux://favicon/host/github.com.svg").is_err());
    }

    #[test]
    fn parses_original_favicon_url_and_prioritizes_site_icon_before_fallback() {
        let proxy_url = FaviconSource::resolve(
            "https://en.wikipedia.org/static/favicon/wikipedia.ico",
            "https://en.wikipedia.org/wiki/Kyoto",
            "vmux",
        )
        .unwrap();
        let req = FaviconProxyEnvelope::parse(&proxy_url).unwrap().unwrap();
        assert_eq!(req.host, "en.wikipedia.org");
        assert_eq!(
            req.candidate_urls(),
            vec![
                "https://en.wikipedia.org/static/favicon/wikipedia.ico",
                "https://en.wikipedia.org/favicon.ico",
                "https://www.google.com/s2/favicons?domain=en.wikipedia.org&sz=64",
            ]
        );
        assert!(FaviconProxyEnvelope::parse("vmux://favicon/url/not_valid_base64!!!").is_err());
        assert!(FaviconProxyEnvelope::parse("vmux://favicon/url/").is_err());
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

    #[test]
    fn deduplicates_concurrent_favicon_requests_via_ecs_in_flight_entity() {
        let mut app = App::new();
        app.add_plugins(FaviconProxyPlugin);
        app.world_mut().resource_mut::<FaviconProxyRuntime>().client = None;
        let sender = app.world().resource::<FaviconProxySender>().clone();
        let (tx1, rx1) = vmux_channel::ChannelSender::bounded(1);
        let (tx2, rx2) = vmux_channel::ChannelSender::bounded(1);
        let url = "vmux://favicon/host/dedup-test.example.invalid.png";
        assert!(FaviconProxyEnvelope::handle_cef(
            url,
            Responser(tx1),
            &sender
        ));
        assert!(FaviconProxyEnvelope::handle_cef(
            url,
            Responser(tx2),
            &sender
        ));
        let mut r1 = None;
        let mut r2 = None;
        for _ in 0..200 {
            app.update();
            if r1.is_none() {
                r1 = rx1.try_recv();
            }
            if r2.is_none() {
                r2 = rx2.try_recv();
            }
            if r1.is_some() && r2.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(r1.unwrap().status_code, 404);
        assert_eq!(r2.unwrap().status_code, 404);
        let remaining = app
            .world_mut()
            .query::<&FaviconInFlight>()
            .iter(app.world())
            .count();
        assert_eq!(remaining, 0);
    }
}
