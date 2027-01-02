use std::path::PathBuf;
use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_cef::core::prelude::{Responser, SchemeResponse};
use vmux_ecs::JobWake;
use vmux_ecs::channel::{ChannelReceiver, ChannelSender};
use vmux_http::client::{BoundedResponse, Client, ClientConfig, ClientRequest, ClientResponse};
use vmux_job::worker::{WorkerPool, WorkerTask};
use vmux_path::{AtomicPublication, BoundedRegular};
use vmux_profile::{Paths, SessionEnvironment};

const MAX_TILE_BYTES: usize = 512 * 1024;
const TILE_WORKER_COUNT: usize = 4;
const TILE_QUEUE_CAPACITY: usize = 128;
const PNG_MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

pub(crate) const TRANSPARENT_PNG: &[u8] = &[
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
        let client = Client::try_from(ClientConfig {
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
                pool: WorkerPool::from(("vmux-map-tile", TILE_WORKER_COUNT, TILE_QUEUE_CAPACITY)),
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
    pool: WorkerPool,
    client: Option<Client>,
}

#[derive(Component)]
struct MapTileInFlight {
    responser: Responser,
    task: WorkerTask<Vec<u8>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MapTileTheme {
    Light,
    Dark,
}

impl From<MapTileTheme> for &'static str {
    fn from(theme: MapTileTheme) -> Self {
        match theme {
            MapTileTheme::Light => "light",
            MapTileTheme::Dark => "dark",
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

impl From<MapTileRequest> for String {
    fn from(request: MapTileRequest) -> Self {
        format!(
            "https://tile.openstreetmap.org/{}/{}/{}.png",
            request.zoom, request.x, request.y
        )
    }
}

impl From<MapTileRequest> for PathBuf {
    fn from(request: MapTileRequest) -> Self {
        Paths::from(())
            .data
            .clone()
            .join("cache")
            .join("map-tiles-osm")
            .join(<&'static str>::from(request.theme))
            .join(request.zoom.to_string())
            .join(request.x.to_string())
            .join(format!("{}.png", request.y))
    }
}

impl TryFrom<&str> for MapTileRequest {
    type Error = Option<&'static str>;

    fn try_from(request_url: &str) -> Result<Self, Self::Error> {
        let parsed = url::Url::parse(request_url).map_err(|_| Some("map tile URL is invalid"))?;
        if parsed.scheme() != "vmux" || parsed.host_str() != Some("map") {
            return Err(None);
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
            return Err(Some("map tile path is invalid"));
        };
        let theme = match theme_s {
            "light" => MapTileTheme::Light,
            "dark" => MapTileTheme::Dark,
            _ => return Err(Some("map tile theme is unsupported")),
        };
        let Some(y_s) = y_png.strip_suffix(".png") else {
            return Err(Some("map tile must be a png"));
        };
        let zoom = z_s
            .parse::<u8>()
            .map_err(|_| Some("map tile zoom is invalid"))?;
        let x = x_s
            .parse::<u32>()
            .map_err(|_| Some("map tile x is invalid"))?;
        let y = y_s
            .parse::<u32>()
            .map_err(|_| Some("map tile y is invalid"))?;
        if zoom > 18 || x >= (1u32 << zoom) || y >= (1u32 << zoom) {
            return Err(Some("map tile coordinates out of range"));
        }
        Ok(Self { theme, zoom, x, y })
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
        let task = WorkerTask::try_from((&runtime.pool, waker, move || {
            let cache = PathBuf::from(request);
            if let Ok(cached) =
                Vec::<u8>::try_from(BoundedRegular(cache.as_ref(), MAX_TILE_BYTES as u64))
                && cached.starts_with(PNG_MAGIC)
            {
                return cached;
            }
            if SessionEnvironment::from(()).test
                && vmux_profile::AgentHomeIsolated::from(&Paths::from(())).0
            {
                return TRANSPARENT_PNG.to_vec();
            }
            let Some(client) = client.as_ref() else {
                return TRANSPARENT_PNG.to_vec();
            };
            let Ok(url) = url::Url::parse(&String::from(request)) else {
                return TRANSPARENT_PNG.to_vec();
            };
            let Ok(response) = ClientResponse::try_from((client, ClientRequest::from(url))) else {
                return TRANSPARENT_PNG.to_vec();
            };
            if !response.status.is_success() {
                return TRANSPARENT_PNG.to_vec();
            }
            let Ok(bytes) =
                Vec::<u8>::try_from(BoundedResponse(response, MAX_TILE_BYTES, "map tile"))
            else {
                return TRANSPARENT_PNG.to_vec();
            };
            if !bytes.starts_with(PNG_MAGIC) {
                return TRANSPARENT_PNG.to_vec();
            }
            let _ = AtomicPublication::from((cache.as_ref(), bytes.as_ref())).result;
            bytes
        }))
        .ok();
        if let Some(task) = task {
            commands.spawn(MapTileInFlight {
                responser: envelope.responser,
                task,
            });
        } else {
            let _ = envelope.responser.0.send(SchemeResponse {
                mime_type: "image/png".to_string(),
                status_code: 200,
                data: TRANSPARENT_PNG.to_vec(),
            });
        }
    }
}

fn complete(mut in_flight: Populated<(Entity, &mut MapTileInFlight)>, mut commands: Commands) {
    for (entity, mut entry) in &mut in_flight {
        let bytes = match entry.task.next() {
            Some(Ok(bytes)) => bytes,
            Some(Err(_)) => TRANSPARENT_PNG.to_vec(),
            None if bool::from(&entry.task) => TRANSPARENT_PNG.to_vec(),
            None => continue,
        };
        let _ = entry.responser.0.send(SchemeResponse {
            mime_type: "image/png".to_string(),
            status_code: 200,
            data: bytes,
        });
        commands.entity(entity).despawn();
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use super::*;

    #[test]
    fn parses_valid_tiles_and_rejects_invalid_requests() {
        let req = MapTileRequest::try_from("vmux://map/tiles/light/13/3888/3124.png").unwrap();
        assert_eq!(req.theme, MapTileTheme::Light);
        assert_eq!((req.zoom, req.x, req.y), (13, 3888, 3124));
        assert_eq!(
            String::from(req),
            "https://tile.openstreetmap.org/13/3888/3124.png"
        );

        let dark = MapTileRequest::try_from("vmux://map/tiles/dark/2/3/1.png").unwrap();
        assert_eq!(
            String::from(dark),
            "https://tile.openstreetmap.org/2/3/1.png"
        );

        assert_eq!(
            MapTileRequest::try_from("vmux://editor/assets/index.css"),
            Err(None)
        );
        assert!(matches!(
            MapTileRequest::try_from("vmux://map/tiles/osm/2/0/0.png"),
            Err(Some(_))
        ));
        assert!(matches!(
            MapTileRequest::try_from("vmux://map/tiles/light/19/0/0.png"),
            Err(Some(_))
        ));
        assert!(matches!(
            MapTileRequest::try_from("vmux://map/tiles/light/2/4/0.png"),
            Err(Some(_))
        ));
        assert!(matches!(
            MapTileRequest::try_from("vmux://map/tiles/light/2/0/0.svg"),
            Err(Some(_))
        ));
    }

    #[test]
    fn serves_transparent_fallback_via_ecs_when_client_is_absent() {
        let mut app = App::new();
        app.add_plugins(MapTileProxyPlugin);
        app.world_mut().resource_mut::<MapTileProxyRuntime>().client = None;
        let sender = app.world().resource::<MapTileProxySender>().clone();
        let (tx, rx) = ChannelSender::bounded(1);
        let request =
            MapTileRequest::try_from("vmux://map/tiles/light/18/262143/262143.png").unwrap();
        assert!(
            sender
                .0
                .send(MapTileProxyEnvelope {
                    request,
                    responser: Responser(tx),
                })
                .is_ok()
        );
        let mut response = None;
        for _ in 0..200 {
            app.update();
            if let Some(received) = rx.try_recv() {
                response = Some(received);
                break;
            }
            thread::sleep(Duration::from_millis(5));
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
