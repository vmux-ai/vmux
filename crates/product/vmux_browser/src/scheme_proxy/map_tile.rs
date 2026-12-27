use std::path::PathBuf;
use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_cef::core::prelude::{CefResponse, Responser};
use vmux_channel::{ChannelReceiver, ChannelSender};
use vmux_ecs::JobWake;
use vmux_http::client::{HttpClient, HttpClientConfig, HttpClientRequest};
use vmux_job::blocking::{BlockingPool, BlockingTask};
use vmux_path::{AtomicFile, BoundedFile};
use vmux_profile::{ProfilePaths, SessionEnvironment};

const MAX_TILE_BYTES: usize = 512 * 1024;
const TILE_WORKER_COUNT: usize = 4;
const TILE_QUEUE_CAPACITY: usize = 128;
const PNG_MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

const TRANSPARENT_PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0a, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d, 0xb4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae,
    0x42, 0x60, 0x82,
];

pub(crate) struct MapTileProxyPlugin;

impl Plugin for MapTileProxyPlugin {
    fn build(&self, app: &mut App) {
        let (sender, receiver) = ChannelSender::unbounded();
        let client = HttpClient::new(HttpClientConfig {
            connect_timeout: Duration::from_secs(3),
            timeout: Duration::from_secs(6),
            user_agent: Some(
                concat!("Vmux/", env!("CARGO_PKG_VERSION"), " (+https://vmux.ai)").into(),
            ),
            ..Default::default()
        })
        .ok();
        app.insert_resource(MapTileProxySender(sender))
            .insert_resource(MapTileProxyReceiver(receiver.0))
            .insert_resource(MapTileProxyRuntime {
                pool: BlockingPool::new("vmux-map-tile", TILE_WORKER_COUNT, TILE_QUEUE_CAPACITY),
                client,
            })
            .add_systems(PostUpdate, (complete, drain).chain());
    }
}

pub(crate) struct MapTileProxyEnvelope {
    pub(crate) request: MapTileRequest,
    pub(crate) responser: Responser,
}

#[derive(Resource, Clone)]
pub(crate) struct MapTileProxySender(pub(crate) ChannelSender<MapTileProxyEnvelope>);

#[derive(Resource)]
struct MapTileProxyReceiver(ChannelReceiver<MapTileProxyEnvelope>);

#[derive(Resource)]
struct MapTileProxyRuntime {
    pool: BlockingPool,
    client: Option<HttpClient>,
}

#[derive(Component)]
struct MapTileInFlight {
    responser: Responser,
    task: BlockingTask<Vec<u8>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MapTileTheme {
    Light,
    Dark,
}

impl MapTileTheme {
    fn slug(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MapTileRequest {
    theme: MapTileTheme,
    zoom: u8,
    x: u32,
    y: u32,
}

impl MapTileRequest {
    fn upstream_url(self) -> String {
        format!(
            "https://tile.openstreetmap.org/{}/{}/{}.png",
            self.zoom, self.x, self.y
        )
    }

    fn cache_path(self) -> PathBuf {
        ProfilePaths::current()
            .shared_data()
            .join("cache")
            .join("map-tiles-osm")
            .join(self.theme.slug())
            .join(self.zoom.to_string())
            .join(self.x.to_string())
            .join(format!("{}.png", self.y))
    }

    fn is_offline_test() -> bool {
        SessionEnvironment::is_test() && ProfilePaths::current().isolates_agent_home()
    }

    fn load_or_fetch(self, client: Option<&HttpClient>) -> Vec<u8> {
        let cache = self.cache_path();
        if let Ok(cached) = BoundedFile::read_regular(&cache, MAX_TILE_BYTES as u64)
            && cached.starts_with(PNG_MAGIC)
        {
            return cached;
        }
        if Self::is_offline_test() {
            return TRANSPARENT_PNG.to_vec();
        }
        let Some(client) = client else {
            return TRANSPARENT_PNG.to_vec();
        };
        let Ok(url) = url::Url::parse(&self.upstream_url()) else {
            return TRANSPARENT_PNG.to_vec();
        };
        let Ok(response) = client.send(HttpClientRequest::get(url)) else {
            return TRANSPARENT_PNG.to_vec();
        };
        if !response.status().is_success() {
            return TRANSPARENT_PNG.to_vec();
        }
        let Ok(bytes) = response.read_bounded(MAX_TILE_BYTES, "map tile") else {
            return TRANSPARENT_PNG.to_vec();
        };
        if !bytes.starts_with(PNG_MAGIC) {
            return TRANSPARENT_PNG.to_vec();
        }
        let _ = AtomicFile::write(&cache, &bytes);
        bytes
    }

    fn png_response(data: Vec<u8>) -> CefResponse {
        CefResponse {
            mime_type: "image/png".to_string(),
            status_code: 200,
            data,
        }
    }
}

impl MapTileProxyEnvelope {
    pub(crate) fn parse(request_url: &str) -> Result<Option<MapTileRequest>, &'static str> {
        let parsed = url::Url::parse(request_url).map_err(|_| "map tile URL is invalid")?;
        if parsed.scheme() != "vmux" || parsed.host_str() != Some("map") {
            return Ok(None);
        }
        let path = parsed.path().trim_start_matches('/');
        let mut parts = path.split('/');
        let (Some("tiles"), Some(theme_s), Some(z_s), Some(x_s), Some(y_png), None) = (
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
        ) else {
            return Err("map tile path is invalid");
        };
        let theme = match theme_s {
            "light" => MapTileTheme::Light,
            "dark" => MapTileTheme::Dark,
            _ => return Err("map tile theme is unsupported"),
        };
        let Some(y_s) = y_png.strip_suffix(".png") else {
            return Err("map tile must be a png");
        };
        let zoom = z_s.parse::<u8>().map_err(|_| "map tile zoom is invalid")?;
        let x = x_s.parse::<u32>().map_err(|_| "map tile x is invalid")?;
        let y = y_s.parse::<u32>().map_err(|_| "map tile y is invalid")?;
        if zoom > 18 || x >= (1u32 << zoom) || y >= (1u32 << zoom) {
            return Err("map tile coordinates out of range");
        }
        Ok(Some(MapTileRequest { theme, zoom, x, y }))
    }

    pub(crate) fn enqueue(self, sender: &MapTileProxySender) {
        if let Err(error) = sender.0.send(self) {
            let _ = error
                .into_inner()
                .responser
                .0
                .send(MapTileRequest::png_response(TRANSPARENT_PNG.to_vec()));
        }
    }

    pub(crate) fn handle_cef(url: &str, responser: Responser, sender: &MapTileProxySender) -> bool {
        match Self::parse(url) {
            Ok(Some(request)) => {
                Self { request, responser }.enqueue(sender);
                true
            }
            Ok(None) => false,
            Err(error) => {
                bevy_log::error!("map tile asset rejected url={url}: {error}");
                let _ = responser.0.send(CefResponse {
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
    receiver: Res<MapTileProxyReceiver>,
    runtime: Res<MapTileProxyRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    while let Some(envelope) = receiver.0.try_recv() {
        let request = envelope.request;
        let client = runtime.client.clone();
        let waker = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
        if let Some(task) = runtime
            .pool
            .spawn(waker, move || request.load_or_fetch(client.as_ref()))
        {
            commands.spawn(MapTileInFlight {
                responser: envelope.responser,
                task,
            });
        } else {
            let _ = envelope
                .responser
                .0
                .send(MapTileRequest::png_response(TRANSPARENT_PNG.to_vec()));
        }
    }
}

fn complete(mut in_flight: Populated<(Entity, &mut MapTileInFlight)>, mut commands: Commands) {
    for (entity, mut entry) in &mut in_flight {
        let bytes = match entry.task.poll() {
            Some(Ok(bytes)) => bytes,
            Some(Err(_)) => TRANSPARENT_PNG.to_vec(),
            None if entry.task.is_finished() => TRANSPARENT_PNG.to_vec(),
            None => continue,
        };
        let _ = entry.responser.0.send(MapTileRequest::png_response(bytes));
        commands.entity(entity).despawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_tiles_and_rejects_invalid_requests() {
        let req = MapTileProxyEnvelope::parse("vmux://map/tiles/light/13/3888/3124.png")
            .unwrap()
            .unwrap();
        assert_eq!(req.theme, MapTileTheme::Light);
        assert_eq!((req.zoom, req.x, req.y), (13, 3888, 3124));
        assert_eq!(
            req.upstream_url(),
            "https://tile.openstreetmap.org/13/3888/3124.png"
        );

        let dark = MapTileProxyEnvelope::parse("vmux://map/tiles/dark/2/3/1.png")
            .unwrap()
            .unwrap();
        assert_eq!(
            dark.upstream_url(),
            "https://tile.openstreetmap.org/2/3/1.png"
        );

        assert_eq!(
            MapTileProxyEnvelope::parse("vmux://editor/assets/index.css").unwrap(),
            None
        );
        assert!(MapTileProxyEnvelope::parse("vmux://map/tiles/osm/2/0/0.png").is_err());
        assert!(MapTileProxyEnvelope::parse("vmux://map/tiles/light/19/0/0.png").is_err());
        assert!(MapTileProxyEnvelope::parse("vmux://map/tiles/light/2/4/0.png").is_err());
        assert!(MapTileProxyEnvelope::parse("vmux://map/tiles/light/2/0/0.svg").is_err());
    }

    #[test]
    fn serves_transparent_fallback_via_ecs_when_client_is_absent() {
        let mut app = App::new();
        app.add_plugins(MapTileProxyPlugin);
        app.world_mut().resource_mut::<MapTileProxyRuntime>().client = None;
        let sender = app.world().resource::<MapTileProxySender>().clone();
        let (tx, rx) = vmux_channel::ChannelSender::bounded(1);
        assert!(MapTileProxyEnvelope::handle_cef(
            "vmux://map/tiles/light/18/262143/262143.png",
            Responser(tx),
            &sender,
        ));
        let mut response = None;
        for _ in 0..200 {
            app.update();
            if let Some(received) = rx.try_recv() {
                response = Some(received);
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let response = response.unwrap();
        assert_eq!(response.status_code, 200);
        assert_eq!(response.mime_type, "image/png");
        assert_eq!(response.data, TRANSPARENT_PNG);
        let remaining = app
            .world_mut()
            .query::<&MapTileInFlight>()
            .iter(app.world())
            .count();
        assert_eq!(remaining, 0);
    }
}
