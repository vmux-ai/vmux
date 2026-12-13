use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use vmux_ecs::profile::ProfilePaths;
use vmux_http::client::{HttpClient, HttpClientConfig, HttpClientRequest};
use vmux_job::blocking::BlockingPool;
use vmux_path::{AtomicFile, BoundedFile};

use super::favicon::ProxyReply;

const MAX_TILE_BYTES: usize = 512 * 1024;
const TILE_WORKER_COUNT: usize = 4;
const TILE_QUEUE_CAPACITY: usize = 128;
const PNG_MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

static TILE_POOL: LazyLock<BlockingPool> =
    LazyLock::new(|| BlockingPool::new("vmux-map-tile", TILE_WORKER_COUNT, TILE_QUEUE_CAPACITY));
const TRANSPARENT_PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0a, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d, 0xb4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae,
    0x42, 0x60, 0x82,
];

static TILE_CLIENT: LazyLock<Option<HttpClient>> = LazyLock::new(|| {
    HttpClient::new(HttpClientConfig {
        connect_timeout: Duration::from_secs(3),
        timeout: Duration::from_secs(6),
        user_agent: Some(concat!("Vmux/", env!("CARGO_PKG_VERSION"), " (+https://vmux.ai)").into()),
        ..Default::default()
    })
    .ok()
});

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
    pub(crate) fn parse(request_url: &str) -> Result<Option<Self>, &'static str> {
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

    fn load_or_fetch(self) -> Vec<u8> {
        let cache = self.cache_path();
        if let Ok(cached) = BoundedFile::read_regular(&cache, MAX_TILE_BYTES as u64)
            && cached.starts_with(PNG_MAGIC)
        {
            return cached;
        }
        if Self::is_offline_test() {
            return TRANSPARENT_PNG.to_vec();
        }
        let Some(client) = TILE_CLIENT.as_ref() else {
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

    pub(crate) fn fetch(self, reply: ProxyReply) {
        let slot = Arc::new(Mutex::new(Some(reply)));
        let task_slot = Arc::clone(&slot);
        if let Some(task) = TILE_POOL.spawn(None, move || {
            let bytes = self.load_or_fetch();
            if let Some(reply) = task_slot.lock().unwrap_or_else(|e| e.into_inner()).take() {
                reply(200, "image/png", bytes);
            }
        }) {
            std::mem::forget(task);
        } else if let Some(reply) = slot.lock().unwrap_or_else(|e| e.into_inner()).take() {
            reply(200, "image/png", TRANSPARENT_PNG.to_vec());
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
                bevy::log::error!("map tile asset rejected url={url}: {error}");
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
}
