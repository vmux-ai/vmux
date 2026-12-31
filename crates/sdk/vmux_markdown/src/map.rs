use std::f64::consts::PI;
use std::fmt::Write;
use std::iter;

pub const MAP_VIEWPORT_WIDTH: f64 = 560.0;
pub const MAP_VIEWPORT_HEIGHT: f64 = 220.0;
const TILE_SIZE: f64 = 256.0;
const MIN_ZOOM: u8 = 2;
const MAX_ZOOM: u8 = 16;
const SINGLE_STOP_ZOOM: u8 = 14;
const MAX_MERCATOR_LAT: f64 = 85.051_128_78;
const DEFAULT_TILE_SCHEME: &str = match option_env!("VMUX_APP_SCHEME") {
    Some(scheme) if !scheme.is_empty() => scheme,
    _ => "vmux",
};

#[derive(Clone, Debug, PartialEq)]
pub struct MapStop {
    pub day: Option<String>,
    pub name: String,
    pub coords: Option<(f64, f64)>,
    pub note: Option<String>,
}

impl TryFrom<&str> for MapStop {
    type Error = ();

    fn try_from(line: &str) -> Result<Self, Self::Error> {
        let trimmed = line.trim().trim_start_matches(['-', '*', '•']).trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            return Err(());
        }
        let parse_coords = |raw: &str| {
            let cleaned = raw
                .trim()
                .trim_matches(|ch| matches!(ch, '(' | ')' | '[' | ']'));
            let (lat_s, lon_s) = cleaned.split_once(',')?;
            let (lat, lon) = (
                lat_s.trim().parse::<f64>().ok()?,
                lon_s.trim().parse::<f64>().ok()?,
            );
            let valid = lat.is_finite()
                && lon.is_finite()
                && (-90.0..=90.0).contains(&lat)
                && (-180.0..=180.0).contains(&lon);
            valid.then_some((lat, lon))
        };
        let non_empty = |s: &str| (!s.is_empty()).then(|| s.to_string());
        let parts: Vec<&str> = trimmed.split('|').map(str::trim).collect();
        let (day, name, coords, note) = match parts.as_slice() {
            [day, name, third, fourth, rest @ ..] => {
                let coords = parse_coords(third);
                let tail: Vec<&str> = if coords.is_some() {
                    iter::once(*fourth)
                        .chain(rest.iter().copied())
                        .filter(|p| !p.is_empty())
                        .collect()
                } else {
                    [*third, *fourth]
                        .into_iter()
                        .chain(rest.iter().copied())
                        .filter(|p| !p.is_empty())
                        .collect()
                };
                (non_empty(day), *name, coords, non_empty(&tail.join(" · ")))
            }
            [a, b, c] => match (parse_coords(b), parse_coords(c)) {
                (Some(coords), _) => (None, *a, Some(coords), non_empty(c)),
                (None, Some(coords)) => (non_empty(a), *b, Some(coords), None),
                (None, None) => (non_empty(a), *b, None, non_empty(c)),
            },
            [a, b] => match parse_coords(b) {
                Some(coords) => (None, *a, Some(coords), None),
                None => (None, *a, None, non_empty(b)),
            },
            [single] => match single.split_once(':') {
                Some((name, right)) if parse_coords(right).is_some() => {
                    (None, name.trim(), parse_coords(right), None)
                }
                _ => (None, *single, None, None),
            },
            [] => return Err(()),
        };
        if name.is_empty() {
            return Err(());
        }
        Ok(Self {
            day,
            name: name.to_string(),
            coords,
            note,
        })
    }
}

impl From<&MapStop> for String {
    fn from(stop: &MapStop) -> Self {
        if let Some((lat, lon)) = stop.coords {
            return format!(
                "https://www.openstreetmap.org/?mlat={lat:.5}&mlon={lon:.5}#map=15/{lat:.5}/{lon:.5}"
            );
        }
        let mut out = Self::from("https://www.openstreetmap.org/search?query=");
        for byte in stop.name.bytes() {
            if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
                out.push(char::from(byte));
            } else if byte == b' ' {
                out.push('+');
            } else {
                let _ = Write::write_fmt(&mut out, format_args!("%{byte:02X}"));
            }
        }
        out
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MapTile {
    pub zoom: u8,
    pub x: u32,
    pub y: u32,
    pub left_pct: f64,
    pub top_pct: f64,
    pub width_pct: f64,
    pub height_pct: f64,
    pub light_url: String,
    pub dark_url: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProjectedPin {
    pub number: usize,
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapViewportSpec<'a> {
    pub stops: &'a [MapStop],
    pub width: f64,
    pub height: f64,
    pub tile_scheme: &'a str,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MapViewport {
    pub zoom: u8,
    pub width: f64,
    pub height: f64,
    pub tiles: Vec<MapTile>,
    pub pins: Vec<ProjectedPin>,
}

#[derive(Clone, Copy)]
struct Mercator(u8);

impl From<(&[(usize, f64, f64)], f64, f64)> for Mercator {
    fn from((plotted, width, height): (&[(usize, f64, f64)], f64, f64)) -> Self {
        if plotted.len() == 1 {
            return Self(SINGLE_STOP_ZOOM);
        }
        let max_span_x = (width - 88.0).max(width * 0.5);
        let max_span_y = (height - 68.0).max(height * 0.5);
        for z in (MIN_ZOOM..=MAX_ZOOM).rev() {
            let world = TILE_SIZE * f64::from(1u32 << z);
            let mut min_x = f64::INFINITY;
            let mut max_x = f64::NEG_INFINITY;
            let mut min_y = f64::INFINITY;
            let mut max_y = f64::NEG_INFINITY;
            for &(_, lat, lon) in plotted {
                let x = ((lon.clamp(-180.0, 180.0) + 180.0) / 360.0) * world;
                let rad = lat.clamp(-MAX_MERCATOR_LAT, MAX_MERCATOR_LAT).to_radians();
                let merc = (rad.tan() + (1.0 / rad.cos())).ln();
                let y = (1.0 - merc / PI) * 0.5 * world;
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
            }
            if (max_x - min_x) <= max_span_x && (max_y - min_y) <= max_span_y {
                return Self(z);
            }
        }
        Self(MIN_ZOOM)
    }
}

impl TryFrom<MapViewportSpec<'_>> for MapViewport {
    type Error = ();

    fn try_from(spec: MapViewportSpec<'_>) -> Result<Self, Self::Error> {
        let tile_scheme = spec.tile_scheme.trim();
        if !spec.width.is_finite()
            || !spec.height.is_finite()
            || spec.width <= 0.0
            || spec.height <= 0.0
            || tile_scheme.is_empty()
        {
            return Err(());
        }
        let plotted: Vec<(usize, f64, f64)> = spec
            .stops
            .iter()
            .enumerate()
            .filter_map(|(idx, stop)| {
                stop.coords
                    .filter(|(lat, lon)| lat.is_finite() && lon.is_finite())
                    .map(|(lat, lon)| (idx + 1, lat, lon))
            })
            .collect();
        if plotted.is_empty() {
            return Err(());
        }
        let zoom = Mercator::from((plotted.as_slice(), spec.width, spec.height)).0;
        let world = TILE_SIZE * f64::from(1u32 << zoom);
        let project = |lat: f64, lon: f64| -> (f64, f64) {
            let x = ((lon.clamp(-180.0, 180.0) + 180.0) / 360.0) * world;
            let rad = lat.clamp(-MAX_MERCATOR_LAT, MAX_MERCATOR_LAT).to_radians();
            let merc = (rad.tan() + (1.0 / rad.cos())).ln();
            (x, (1.0 - merc / PI) * 0.5 * world)
        };
        let mut min_x = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for &(_, lat, lon) in &plotted {
            let (x, y) = project(lat, lon);
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
        let origin_x = (min_x + max_x) * 0.5 - spec.width * 0.5;
        let origin_y = (min_y + max_y) * 0.5 - spec.height * 0.5;
        let pins = plotted
            .iter()
            .map(|&(number, lat, lon)| {
                let (wx, wy) = project(lat, lon);
                ProjectedPin {
                    number,
                    x: wx - origin_x,
                    y: wy - origin_y,
                }
            })
            .collect();
        let n = 1i64 << zoom;
        let tx_min = (origin_x / TILE_SIZE).floor() as i64;
        let tx_max = ((origin_x + spec.width) / TILE_SIZE)
            .floor()
            .min(tx_min as f64 + 32.0) as i64;
        let ty_min = ((origin_y / TILE_SIZE).floor() as i64).clamp(0, n - 1);
        let ty_max = (((origin_y + spec.height) / TILE_SIZE).floor() as i64)
            .clamp(ty_min, (ty_min + 32).min(n - 1));
        let width_pct = (TILE_SIZE / spec.width) * 100.0;
        let height_pct = (TILE_SIZE / spec.height) * 100.0;
        let scheme = tile_scheme.to_ascii_lowercase();
        let mut tiles = Vec::new();
        for ty in ty_min..=ty_max {
            for tx in tx_min..=tx_max {
                let wrapped_x = tx.rem_euclid(n) as u32;
                let y = ty as u32;
                tiles.push(MapTile {
                    zoom,
                    x: wrapped_x,
                    y,
                    left_pct: ((tx as f64 * TILE_SIZE - origin_x) / spec.width) * 100.0,
                    top_pct: ((ty as f64 * TILE_SIZE - origin_y) / spec.height) * 100.0,
                    width_pct,
                    height_pct,
                    light_url: format!("{scheme}://map/tiles/light/{zoom}/{wrapped_x}/{y}.png"),
                    dark_url: format!("{scheme}://map/tiles/dark/{zoom}/{wrapped_x}/{y}.png"),
                });
            }
        }
        Ok(Self {
            zoom,
            width: spec.width,
            height: spec.height,
            tiles,
            pins,
        })
    }
}

impl TryFrom<(&[MapStop], f64, f64)> for MapViewport {
    type Error = ();

    fn try_from((stops, width, height): (&[MapStop], f64, f64)) -> Result<Self, Self::Error> {
        Self::try_from(MapViewportSpec {
            stops,
            width,
            height,
            tile_scheme: DEFAULT_TILE_SCHEME,
        })
    }
}

impl From<&MapViewport> for String {
    fn from(viewport: &MapViewport) -> Self {
        viewport
            .pins
            .iter()
            .map(|pin| format!("{:.1},{:.1}", pin.x, pin.y))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

#[cfg(feature = "html")]
pub(crate) struct MapHtmlRenderer<'a> {
    pub(crate) title: &'a str,
    pub(crate) open_label: &'a str,
    pub(crate) tile_scheme: &'a str,
    pub(crate) stops: &'a [MapStop],
}

#[cfg(feature = "html")]
impl From<MapHtmlRenderer<'_>> for String {
    fn from(renderer: MapHtmlRenderer<'_>) -> Self {
        let stops = renderer.stops;
        let escape = |raw: &str| {
            raw.replace('&', "&amp;")
                .replace('"', "&quot;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
        };
        let mut out = Self::with_capacity(2048);
        let title = escape(renderer.title);
        let open_label = escape(renderer.open_label);
        out.push_str("<div class=\"chat-map-card\"><div class=\"chat-map-head\"><span class=\"chat-map-title\">");
        out.push_str(&title);
        out.push_str("</span><span class=\"chat-map-count\">");
        out.push_str(&stops.len().to_string());
        out.push_str("</span></div>");
        if let Ok(viewport) = MapViewport::try_from(MapViewportSpec {
            stops,
            width: MAP_VIEWPORT_WIDTH,
            height: MAP_VIEWPORT_HEIGHT,
            tile_scheme: renderer.tile_scheme,
        }) {
            out.push_str("<div class=\"chat-map-canvas\"><div class=\"chat-map-tiles\" aria-hidden=\"true\">");
            for tile in &viewport.tiles {
                let pos = format!(
                    "left:{:.3}%;top:{:.3}%;width:{:.3}%;height:{:.3}%",
                    tile.left_pct, tile.top_pct, tile.width_pct, tile.height_pct
                );
                out.push_str(&format!(
                    "<img class=\"chat-map-tile chat-map-tile-light\" src=\"{}\" style=\"{pos}\" alt=\"\" loading=\"lazy\" decoding=\"async\"><img class=\"chat-map-tile chat-map-tile-dark\" src=\"{}\" style=\"{pos}\" alt=\"\" loading=\"lazy\" decoding=\"async\">",
                    tile.light_url, tile.dark_url
                ));
            }
            out.push_str(&format!(
                "</div><svg class=\"chat-map-overlay\" viewBox=\"0 0 {:.0} {:.0}\" preserveAspectRatio=\"none\">",
                viewport.width, viewport.height
            ));
            if viewport.pins.len() > 1 {
                let points = Self::from(&viewport);
                out.push_str(&format!(
                    "<polyline class=\"chat-map-route-halo\" points=\"{points}\" fill=\"none\" stroke-width=\"4.5\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><polyline class=\"chat-map-route\" points=\"{points}\" fill=\"none\" stroke-width=\"2.2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>"
                ));
            }
            for pin in &viewport.pins {
                out.push_str(&format!(
                    "<g><circle class=\"chat-map-pin\" cx=\"{:.1}\" cy=\"{:.1}\" r=\"10\" stroke-width=\"2\"/><text class=\"chat-map-pin-label\" x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"middle\">{}</text></g>",
                    pin.x, pin.y, pin.x, pin.y + 3.4, pin.number
                ));
            }
            out.push_str("</svg><span class=\"chat-map-attr\">© OSM · CARTO</span></div>");
        }
        out.push_str("<div class=\"chat-map-list\">");
        for (idx, stop) in stops.iter().enumerate() {
            let href = escape(&Self::from(stop));
            let name = escape(&stop.name);
            out.push_str("<div class=\"chat-map-stop\"><div class=\"chat-map-stop-main\"><span class=\"chat-map-num\">");
            out.push_str(&(idx + 1).to_string());
            out.push_str("</span>");
            if let Some(day) = stop.day.as_deref() {
                out.push_str("<span class=\"chat-map-day\">");
                out.push_str(&escape(day));
                out.push_str("</span>");
            }
            out.push_str("<div class=\"chat-map-stop-text\"><div class=\"chat-map-name\">");
            out.push_str(&name);
            out.push_str("</div>");
            if let Some(note) = stop.note.as_deref() {
                out.push_str("<div class=\"chat-map-note\">");
                out.push_str(&escape(note));
                out.push_str("</div>");
            }
            out.push_str("</div></div><div class=\"chat-map-stop-meta\">");
            if let Some((lat, lon)) = stop.coords {
                out.push_str(&format!(
                    "<span class=\"chat-map-coords\">{lat:.4}, {lon:.4}</span>"
                ));
            }
            out.push_str(&format!(
                "<a class=\"chat-map-open\" href=\"{href}\" target=\"_blank\" rel=\"noopener noreferrer\">{open_label}</a></div></div>"
            ));
        }
        out.push_str("</div></div>");
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_stop_parses_formats_and_builds_osm_links() {
        let full = MapStop::try_from("Day 1 | Alfama | 38.7117, -9.1303 | Tram 28 walk").unwrap();
        assert_eq!(full.day.as_deref(), Some("Day 1"));
        assert_eq!(full.name, "Alfama");
        assert_eq!(full.coords, Some((38.7117, -9.1303)));
        assert_eq!(full.note.as_deref(), Some("Tram 28 walk"));
        assert!(String::from(&full).contains("mlat=38.71170&mlon=-9.13030"));

        let named = MapStop::try_from("Day 2 | Sintra Palace | Scenic view").unwrap();
        assert!(named.coords.is_none());
        assert_eq!(
            String::from(&named),
            "https://www.openstreetmap.org/search?query=Sintra+Palace"
        );
    }

    #[test]
    fn mercator_viewport_fits_lisbon_route_inside_canvas_with_valid_tiles() {
        let stops: Vec<_> = "Day 1 | Baixa-Chiado | 38.7107, -9.1390 | Walkable Tram 28 start\n\
             Day 1 | Alfama Viewpoint | 38.7117, -9.1303 | Sunset over the Tagus\n\
             Day 2 | Belem Tower | 38.6916, -9.2160 | Morning waterfront walk"
            .lines()
            .filter_map(|line| MapStop::try_from(line).ok())
            .collect();
        let viewport =
            MapViewport::try_from((stops.as_slice(), MAP_VIEWPORT_WIDTH, MAP_VIEWPORT_HEIGHT))
                .unwrap();
        assert!((10..=15).contains(&viewport.zoom), "zoom={}", viewport.zoom);
        assert_eq!(viewport.pins.len(), 3);
        for pin in &viewport.pins {
            assert!(pin.x > 10.0 && pin.x < MAP_VIEWPORT_WIDTH - 10.0);
            assert!(pin.y > 10.0 && pin.y < MAP_VIEWPORT_HEIGHT - 10.0);
        }
        assert!(!viewport.tiles.is_empty());
        assert!(viewport.tiles.len() <= 16);
        let max_tile = 1u32 << viewport.zoom;
        for tile in &viewport.tiles {
            assert!(tile.x < max_tile && tile.y < max_tile);
            assert!(tile.light_url.starts_with("vmux://map/tiles/light/"));
            assert!(tile.dark_url.starts_with("vmux://map/tiles/dark/"));
        }
        let custom = MapViewport::try_from(MapViewportSpec {
            stops: &stops,
            width: MAP_VIEWPORT_WIDTH,
            height: MAP_VIEWPORT_HEIGHT,
            tile_scheme: "app",
        })
        .unwrap();
        for tile in &custom.tiles {
            assert!(tile.light_url.starts_with("app://map/tiles/light/"));
            assert!(tile.dark_url.starts_with("app://map/tiles/dark/"));
        }
        assert!(
            MapViewport::try_from(MapViewportSpec {
                stops: &stops,
                width: MAP_VIEWPORT_WIDTH,
                height: MAP_VIEWPORT_HEIGHT,
                tile_scheme: "",
            })
            .is_err()
        );
    }

    #[test]
    fn mercator_viewport_rejects_non_finite_dimensions_and_nan_coords() {
        let valid: Vec<_> = "Day 1 | Alfama | 38.7117, -9.1303 | View"
            .lines()
            .filter_map(|line| MapStop::try_from(line).ok())
            .collect();
        assert!(MapViewport::try_from((valid.as_slice(), f64::NAN, 220.0)).is_err());
        assert!(MapViewport::try_from((valid.as_slice(), f64::INFINITY, 220.0)).is_err());
        assert!(MapViewport::try_from((valid.as_slice(), 560.0, f64::INFINITY)).is_err());

        let nan_stop = vec![MapStop {
            day: None,
            name: "Broken".into(),
            coords: Some((f64::NAN, 0.0)),
            note: None,
        }];
        assert!(MapViewport::try_from((nan_stop.as_slice(), 560.0, 220.0)).is_err());
    }
}
