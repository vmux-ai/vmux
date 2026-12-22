use std::path::PathBuf;
use std::time::Duration;

use async_channel::{Receiver, Sender};
use bevy::prelude::*;
use bevy_cef::core::prelude::{CefResponse, Responser};
use vmux_ecs::profile::ProfilePaths;
use vmux_ecs::{JobWake, JobWakeOps};
use vmux_http::client::{HttpClient, HttpClientConfig, HttpClientRequest};
use vmux_job::blocking::{BlockingPool, BlockingTask};
use vmux_path::{AtomicFile, BoundedFile};

use super::SchemeProxy;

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
        let (sender, receiver) = async_channel::unbounded();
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
            .insert_resource(MapTileProxyReceiver(receiver))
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
pub(crate) struct MapTileProxySender(pub(crate) Sender<MapTileProxyEnvelope>);

#[derive(Resource)]
struct MapTileProxyReceiver(Receiver<MapTileProxyEnvelope>);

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
        let is_test = std::env::var_os("VMUX_TEST").is_some_and(|v| v == "1");
        let is_demo = std::env::var_os("VMUX_DEMO_ISOLATED").is_some_and(|v| v == "1");
        is_test && !is_demo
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

impl SchemeProxy for MapTileRequest {
    type Sender = MapTileProxySender;

    fn parse(request_url: &str) -> Result<Option<Self>, &'static str> {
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
        Ok(Some(Self { theme, zoom, x, y }))
    }

    fn enqueue(self, sender: &Self::Sender, responser: Responser) {
        if let Err(error) = sender.0.try_send(MapTileProxyEnvelope {
            request: self,
            responser,
        }) {
            let _ = error
                .into_inner()
                .responser
                .0
                .send_blocking(Self::png_response(TRANSPARENT_PNG.to_vec()));
        }
    }

    fn handle_cef(url: &str, responser: Responser, sender: &Self::Sender) -> bool {
        match Self::parse(url) {
            Ok(Some(request)) => {
                request.enqueue(sender, responser);
                true
            }
            Ok(None) => false,
            Err(error) => {
                bevy::log::error!("map tile asset rejected url={url}: {error}");
                let _ = responser.0.send_blocking(CefResponse {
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
    while let Ok(envelope) = receiver.0.try_recv() {
        let request = envelope.request;
        let client = runtime.client.clone();
        let waker = JobWakeOps::optional_waker(wake.as_deref());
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
                .send_blocking(MapTileRequest::png_response(TRANSPARENT_PNG.to_vec()));
        }
    }
}

fn complete(mut in_flight: Query<(Entity, &mut MapTileInFlight)>, mut commands: Commands) {
    for (entity, mut entry) in &mut in_flight {
        let bytes = match entry.task.poll() {
            Some(Ok(bytes)) => bytes,
            Some(Err(_)) => TRANSPARENT_PNG.to_vec(),
            None if entry.task.is_finished() => TRANSPARENT_PNG.to_vec(),
            None => continue,
        };
        let _ = entry
            .responser
            .0
            .send_blocking(MapTileRequest::png_response(bytes));
        commands.entity(entity).despawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_tiles_and_rejects_invalid_requests() {
        let req = MapTileRequest::parse("vmux://map/tiles/light/13/3888/3124.png")
            .unwrap()
            .unwrap();
        assert_eq!(req.theme, MapTileTheme::Light);
        assert_eq!((req.zoom, req.x, req.y), (13, 3888, 3124));
        assert_eq!(
            req.upstream_url(),
            "https://tile.openstreetmap.org/13/3888/3124.png"
        );

        let dark = MapTileRequest::parse("vmux://map/tiles/dark/2/3/1.png")
            .unwrap()
            .unwrap();
        assert_eq!(
            dark.upstream_url(),
            "https://tile.openstreetmap.org/2/3/1.png"
        );

        assert_eq!(
            MapTileRequest::parse("vmux://editor/assets/index.css").unwrap(),
            None
        );
        assert!(MapTileRequest::parse("vmux://map/tiles/osm/2/0/0.png").is_err());
        assert!(MapTileRequest::parse("vmux://map/tiles/light/19/0/0.png").is_err());
        assert!(MapTileRequest::parse("vmux://map/tiles/light/2/4/0.png").is_err());
        assert!(MapTileRequest::parse("vmux://map/tiles/light/2/0/0.svg").is_err());
    }

    #[test]
    fn serves_transparent_fallback_via_ecs_when_client_is_absent() {
        let mut app = App::new();
        app.add_plugins(MapTileProxyPlugin);
        app.world_mut().resource_mut::<MapTileProxyRuntime>().client = None;
        let sender = app.world().resource::<MapTileProxySender>().clone();
        let (tx, rx) = async_channel::bounded(1);
        assert!(MapTileRequest::handle_cef(
            "vmux://map/tiles/light/18/262143/262143.png",
            Responser(tx),
            &sender,
        ));
        for _ in 0..200 {
            app.update();
            if !rx.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let response = rx.try_recv().unwrap();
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
