use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::str;
use std::sync::Arc;
use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_cef::core::prelude::{Responser, SchemeResponse};
use vmux_ecs::JobWake;
use vmux_ecs::channel::{ChannelReceiver, ChannelSender};
use vmux_http::client::{
    BoundedResponse, Client, ClientConfig, ClientRequest, ClientResponse, RedirectPolicy,
};
use vmux_job::worker::{WorkerPool, WorkerTask};
use vmux_path::{AtomicPublication, BoundedRegular};
use vmux_profile::{Paths, SessionEnvironment};
use vmux_ui::favicon::{FaviconHash, FaviconProxyUrl};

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
        let client = Client::try_from(ClientConfig {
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
                        let host = h.to_ascii_lowercase();
                        !host.is_empty()
                            && host.len() <= 253
                            && host.contains('.')
                            && !host.contains("..")
                            && !host.starts_with('.')
                            && !host.ends_with('.')
                            && !host.ends_with(".local")
                            && !host.ends_with(".internal")
                            && !host.ends_with(".localhost")
                            && host.parse::<Ipv4Addr>().is_err()
                            && host
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.'))
                    });
                Ok(allowed)
            })),
            ..Default::default()
        })
        .ok();
        app.insert_resource(FaviconProxySender(sender))
            .insert_resource(FaviconProxyReceiver(receiver.0))
            .insert_resource(FaviconProxyRuntime {
                pool: WorkerPool::from((
                    "vmux-favicon",
                    FAVICON_WORKER_COUNT,
                    FAVICON_QUEUE_CAPACITY,
                )),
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
    pool: WorkerPool,
    client: Option<Client>,
}

#[derive(Component)]
struct FaviconInFlight {
    cache_key: String,
    waiters: Vec<Responser>,
    task: WorkerTask<Option<(Vec<u8>, &'static str)>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FaviconProxyRequest {
    original_url: Option<String>,
    host: String,
    cache_key: String,
}

impl From<&FaviconProxyRequest> for Vec<String> {
    fn from(request: &FaviconProxyRequest) -> Self {
        let mut urls = Self::with_capacity(3);
        if let Some(original) = &request.original_url {
            urls.push(original.clone());
        }
        let site_ico = format!("https://{}/favicon.ico", request.host);
        if !urls.iter().any(|u| u == &site_ico) {
            urls.push(site_ico);
        }
        urls.push(format!(
            "https://www.google.com/s2/favicons?domain={}&sz=64",
            request.host
        ));
        urls
    }
}

impl TryFrom<&str> for FaviconProxyRequest {
    type Error = Option<&'static str>;

    fn try_from(request_url: &str) -> Result<Self, Self::Error> {
        let is_public_dns_host = |host: &str| -> bool {
            !host.is_empty()
                && host.len() <= 253
                && host.contains('.')
                && !host.contains("..")
                && !host.starts_with('.')
                && !host.ends_with('.')
                && !host.ends_with(".local")
                && !host.ends_with(".internal")
                && !host.ends_with(".localhost")
                && host.parse::<Ipv4Addr>().is_err()
                && host
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.'))
        };
        let parsed = url::Url::parse(request_url).map_err(|_| Some("favicon URL is invalid"))?;
        if parsed.scheme() != "vmux" || parsed.host_str() != Some("favicon") {
            return Err(None);
        }
        let path = parsed.path().trim_start_matches('/');
        if let Some(encoded) = path.strip_prefix("url/") {
            let decoded = String::try_from(FaviconProxyUrl(encoded))
                .ok()
                .ok_or(Some("favicon URL payload is invalid"))?;
            let target =
                url::Url::parse(&decoded).map_err(|_| Some("favicon target URL is invalid"))?;
            if !matches!(target.scheme(), "http" | "https")
                || !target.username().is_empty()
                || target.password().is_some()
            {
                return Err(Some("favicon target URL is rejected"));
            }
            let host = target
                .host_str()
                .ok_or(Some("favicon target host is missing"))?
                .to_ascii_lowercase();
            if !is_public_dns_host(&host) {
                return Err(Some("favicon target host is invalid"));
            }
            let digest = FaviconHash::from(decoded.as_str()).0;
            return Ok(Self {
                original_url: Some(decoded),
                host,
                cache_key: format!("url-{digest}"),
            });
        }
        let Some(rest) = path.strip_prefix("host/") else {
            return Err(Some("favicon path is invalid"));
        };
        let Some(raw_host) = rest.strip_suffix(".png") else {
            return Err(Some("favicon must end with .png"));
        };
        let host = raw_host.to_ascii_lowercase();
        if !is_public_dns_host(&host) {
            return Err(Some("favicon host is invalid"));
        }
        Ok(Self {
            original_url: None,
            cache_key: format!("host-{host}"),
            host,
        })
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
        if let Some(mut existing) = in_flight
            .iter_mut()
            .find(|item| item.cache_key == envelope.request.cache_key)
        {
            existing.waiters.push(envelope.responser);
            continue;
        }
        queued
            .entry(envelope.request.cache_key.clone())
            .or_insert_with(|| (envelope.request, Vec::new()))
            .1
            .push(envelope.responser);
    }
    for (cache_key, (request, waiters)) in queued {
        let client = runtime.client.clone();
        let waker = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
        let task = WorkerTask::try_from((&runtime.pool, waker, move || {
            let detect_mime = |bytes: &[u8]| -> Option<&'static str> {
                if bytes.starts_with(PNG_MAGIC) {
                    return Some("image/png");
                } else if bytes.starts_with(ICO_MAGIC) {
                    return Some("image/x-icon");
                } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
                    return Some("image/gif");
                } else if bytes.starts_with(JPEG_MAGIC) {
                    return Some("image/jpeg");
                } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
                    return Some("image/webp");
                }
                let lower = str::from_utf8(bytes)
                    .ok()?
                    .trim_start()
                    .to_ascii_lowercase();
                let is_svg = (lower.starts_with("<svg") || lower.starts_with("<?xml"))
                    && lower.contains("<svg");
                let is_unsafe = [
                    "<script",
                    "javascript:",
                    "<foreignobject",
                    "onload=",
                    "onerror=",
                ]
                .iter()
                .any(|bad| lower.contains(bad));
                (is_svg && !is_unsafe).then_some("image/svg+xml")
            };
            let paths = Paths::from(());
            let cache = paths
                .data
                .clone()
                .join("cache/favicons")
                .join(format!("{}.bin", request.cache_key));
            if let Ok(cached) =
                Vec::<u8>::try_from(BoundedRegular(cache.as_ref(), MAX_FAVICON_BYTES as u64))
                && let Some(mime) = detect_mime(&cached)
            {
                return Some((cached, mime));
            }
            if SessionEnvironment::from(()).test && vmux_profile::AgentHomeIsolated::from(&paths).0
            {
                return None;
            }
            let client = client.as_ref()?;
            for candidate in Vec::<String>::from(&request) {
                if let Ok(parsed) = url::Url::parse(&candidate)
                    && let Ok(response) =
                        ClientResponse::try_from((client, ClientRequest::from(parsed)))
                    && response.status.is_success()
                    && let Ok(bytes) =
                        Vec::<u8>::try_from(BoundedResponse(response, MAX_FAVICON_BYTES, "favicon"))
                    && let Some(mime) = detect_mime(&bytes)
                {
                    let _ = AtomicPublication::from((cache.as_ref(), bytes.as_slice())).result;
                    return Some((bytes, mime));
                }
            }
            None
        }))
        .ok();
        if let Some(task) = task {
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
        let result = match entry.task.next() {
            Some(Ok(result)) => result,
            Some(Err(_)) => None,
            None if bool::from(&entry.task) => None,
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
    use std::fs;
    use std::process;
    use std::thread;

    use vmux_ui::favicon::{FaviconUrl, ResolvedFavicon};

    use super::*;

    fn serve_cached(app: &mut App, host: &str, bytes: &[u8]) -> SchemeResponse {
        let cache = Paths::from(())
            .data
            .clone()
            .join("cache")
            .join("favicons")
            .join(format!("host-{host}.bin"));
        let _ = AtomicPublication::from((cache.as_ref(), bytes)).result;
        let sender = app.world().resource::<FaviconProxySender>().clone();
        let (tx, rx) = ChannelSender::bounded(1);
        let request =
            FaviconProxyRequest::try_from(format!("vmux://favicon/host/{host}.png").as_str())
                .unwrap();
        let _ = sender.0.send(FaviconProxyEnvelope {
            request,
            responser: Responser(tx),
        });
        let mut out = None;
        for _ in 0..200 {
            app.update();
            if let Some(response) = rx.try_recv() {
                out = Some(response);
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        let _ = fs::remove_file(&cache);
        out.unwrap()
    }

    #[test]
    fn parses_public_dns_favicon_hosts_and_rejects_private_or_malformed() {
        let req = FaviconProxyRequest::try_from("vmux://favicon/host/github.com.png").unwrap();
        assert_eq!(req.host, "github.com");
        assert_eq!(
            Vec::<String>::from(&req),
            vec![
                "https://github.com/favicon.ico",
                "https://www.google.com/s2/favicons?domain=github.com&sz=64",
            ]
        );
        assert_eq!(
            FaviconProxyRequest::try_from("vmux://history/assets/favicons/history.svg"),
            Err(None)
        );
        assert!(matches!(
            FaviconProxyRequest::try_from("vmux://favicon/host/127.0.0.1.png"),
            Err(Some(_))
        ));
        assert!(matches!(
            FaviconProxyRequest::try_from("vmux://favicon/host/localhost.png"),
            Err(Some(_))
        ));
        assert!(matches!(
            FaviconProxyRequest::try_from("vmux://favicon/host/foo.local.png"),
            Err(Some(_))
        ));
        assert!(matches!(
            FaviconProxyRequest::try_from("vmux://favicon/host/a..b.com.png"),
            Err(Some(_))
        ));
        assert!(matches!(
            FaviconProxyRequest::try_from("vmux://favicon/host/github.com.svg"),
            Err(Some(_))
        ));
    }

    #[test]
    fn parses_original_favicon_url_and_prioritizes_site_icon_before_fallback() {
        let proxy_url = ResolvedFavicon::from((
            FaviconUrl("https://en.wikipedia.org/wiki/Kyoto"),
            "https://en.wikipedia.org/static/favicon/wikipedia.ico",
            "vmux",
        ))
        .0
        .unwrap();
        let req = FaviconProxyRequest::try_from(proxy_url.as_str()).unwrap();
        assert_eq!(req.host, "en.wikipedia.org");
        assert_eq!(
            Vec::<String>::from(&req),
            vec![
                "https://en.wikipedia.org/static/favicon/wikipedia.ico",
                "https://en.wikipedia.org/favicon.ico",
                "https://www.google.com/s2/favicons?domain=en.wikipedia.org&sz=64",
            ]
        );
        assert!(matches!(
            FaviconProxyRequest::try_from("vmux://favicon/url/not_valid_base64!!!"),
            Err(Some(_))
        ));
        assert!(matches!(
            FaviconProxyRequest::try_from("vmux://favicon/url/"),
            Err(Some(_))
        ));
    }

    #[test]
    fn detects_valid_favicon_mimes_and_rejects_html_or_scripted_svg() {
        let mut app = App::new();
        app.add_plugins(FaviconProxyPlugin);
        app.world_mut().resource_mut::<FaviconProxyRuntime>().client = None;
        let pid = process::id();
        for (idx, (bytes, expected)) in [
            (PNG_MAGIC.as_slice(), Some("image/png")),
            (ICO_MAGIC.as_slice(), Some("image/x-icon")),
            (b"GIF89a...".as_slice(), Some("image/gif")),
            (JPEG_MAGIC.as_slice(), Some("image/jpeg")),
            (b"RIFF\x00\x00\x00\x00WEBP".as_slice(), Some("image/webp")),
            (
                b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>".as_slice(),
                Some("image/svg+xml"),
            ),
            (b"<html>404</html>".as_slice(), None),
            (b"<svg><script>alert(1)</script></svg>".as_slice(), None),
            (b"<svg onload=\"alert(1)\"/>".as_slice(), None),
        ]
        .into_iter()
        .enumerate()
        {
            let host = format!("mime-{pid}-{idx}.example.invalid");
            let response = serve_cached(&mut app, &host, bytes);
            match expected {
                Some(mime) => {
                    assert_eq!(response.status_code, 200);
                    assert_eq!(response.mime_type, mime);
                }
                None => assert_eq!(response.status_code, 404),
            }
        }
    }

    #[test]
    fn deduplicates_concurrent_favicon_requests_via_ecs_in_flight_entity() {
        let mut app = App::new();
        app.add_plugins(FaviconProxyPlugin);
        app.world_mut().resource_mut::<FaviconProxyRuntime>().client = None;
        let sender = app.world().resource::<FaviconProxySender>().clone();
        let (tx1, rx1) = ChannelSender::bounded(1);
        let (tx2, rx2) = ChannelSender::bounded(1);
        let url = "vmux://favicon/host/dedup-test.example.invalid.png";
        let req1 = FaviconProxyRequest::try_from(url).unwrap();
        let req2 = FaviconProxyRequest::try_from(url).unwrap();
        assert!(
            sender
                .0
                .send(FaviconProxyEnvelope {
                    request: req1,
                    responser: Responser(tx1),
                })
                .is_ok()
        );
        assert!(
            sender
                .0
                .send(FaviconProxyEnvelope {
                    request: req2,
                    responser: Responser(tx2),
                })
                .is_ok()
        );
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
            thread::sleep(Duration::from_millis(5));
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
