use serde::{Deserialize, Serialize};

use super::linux_json::JsonValue;
use crate::display::{
    DisplayBounds, DisplayId, DisplayName, DisplayRefreshRate, DisplayScaleFactor, DisplaySnapshot,
    DisplayWorkArea,
};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct WlrRandrOutput(pub(crate) Vec<DisplaySnapshot>);

impl TryFrom<&str> for WlrRandrOutput {
    type Error = String;

    fn try_from(raw: &str) -> Result<Self, Self::Error> {
        let field: for<'a> fn(&'a JsonValue, &str) -> Option<&'a JsonValue> =
            |value, key| match value {
                JsonValue::Object(entries) => {
                    entries.iter().find_map(|(k, v)| (k == key).then_some(v))
                }
                _ => None,
            };
        let root = JsonValue::try_from(raw)?;
        let outputs = Option::<&[JsonValue]>::from(&root)
            .ok_or_else(|| "wlr-randr output must be a json array".to_string())?;
        let mut snapshots = Vec::new();
        for item in outputs {
            if field(item, "enabled").and_then(Option::<bool>::from) == Some(false) {
                continue;
            }
            let Some(name) = field(item, "name").and_then(Option::<&str>::from) else {
                continue;
            };
            let description = field(item, "description")
                .and_then(Option::<&str>::from)
                .filter(|desc| !desc.trim().is_empty())
                .unwrap_or(name);
            let pos = field(item, "position");
            let x = pos
                .and_then(|pos| field(pos, "x"))
                .and_then(Option::<i64>::from)
                .unwrap_or(0) as i32;
            let y = pos
                .and_then(|pos| field(pos, "y"))
                .and_then(Option::<i64>::from)
                .unwrap_or(0) as i32;
            let scale = field(item, "scale")
                .and_then(Option::<f64>::from)
                .filter(|&value| value.is_finite() && value > 0.0)
                .unwrap_or(1.0) as f32;

            let modes = field(item, "modes").and_then(Option::<&[JsonValue]>::from);
            let current_mode = modes.and_then(|list| {
                list.iter()
                    .find(|mode| {
                        field(mode, "current").and_then(Option::<bool>::from) == Some(true)
                    })
                    .or_else(|| list.first())
            });
            let width = current_mode
                .and_then(|mode| field(mode, "width"))
                .and_then(Option::<i64>::from)
                .unwrap_or(0)
                .max(0) as u32;
            let height = current_mode
                .and_then(|mode| field(mode, "height"))
                .and_then(Option::<i64>::from)
                .unwrap_or(0)
                .max(0) as u32;
            let refresh = current_mode
                .and_then(|mode| field(mode, "refresh"))
                .and_then(Option::<f64>::from)
                .filter(|&hz| hz.is_finite() && hz > 0.0)
                .map(|hz| hz as f32);

            let bounds = DisplayBounds {
                x,
                y,
                width,
                height,
            };
            snapshots.push(DisplaySnapshot {
                id: DisplayId(format!("wayland:{name}")),
                name: DisplayName(description.to_string()),
                bounds,
                work_area: DisplayWorkArea {
                    x: bounds.x,
                    y: bounds.y,
                    width: bounds.width,
                    height: bounds.height,
                },
                scale_factor: DisplayScaleFactor(scale),
                refresh_rate: DisplayRefreshRate(refresh),
                is_primary: x == 0 && y == 0,
            });
        }
        if !snapshots.is_empty() && !snapshots.iter().any(|snap| snap.is_primary) {
            snapshots[0].is_primary = true;
        }
        Ok(Self(snapshots))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct HyprctlMonitorsOutput(pub(crate) Vec<DisplaySnapshot>);

impl TryFrom<&str> for HyprctlMonitorsOutput {
    type Error = String;

    fn try_from(raw: &str) -> Result<Self, Self::Error> {
        let field: for<'a> fn(&'a JsonValue, &str) -> Option<&'a JsonValue> =
            |value, key| match value {
                JsonValue::Object(entries) => {
                    entries.iter().find_map(|(k, v)| (k == key).then_some(v))
                }
                _ => None,
            };
        let root = JsonValue::try_from(raw)?;
        let monitors = Option::<&[JsonValue]>::from(&root)
            .ok_or_else(|| "hyprctl monitors output must be a json array".to_string())?;
        let mut snapshots = Vec::new();
        for item in monitors {
            if field(item, "disabled").and_then(Option::<bool>::from) == Some(true) {
                continue;
            }
            let Some(name) = field(item, "name").and_then(Option::<&str>::from) else {
                continue;
            };
            let description = field(item, "description")
                .and_then(Option::<&str>::from)
                .filter(|desc| !desc.trim().is_empty())
                .unwrap_or(name);
            let i64_at = |key: &str| field(item, key).and_then(Option::<i64>::from).unwrap_or(0);
            let x = i64_at("x") as i32;
            let y = i64_at("y") as i32;
            let width = i64_at("width").max(0) as u32;
            let height = i64_at("height").max(0) as u32;
            let scale = field(item, "scale")
                .and_then(Option::<f64>::from)
                .filter(|&value| value.is_finite() && value > 0.0)
                .unwrap_or(1.0) as f32;
            let refresh = field(item, "refreshRate")
                .and_then(Option::<f64>::from)
                .filter(|&hz| hz.is_finite() && hz > 0.0)
                .map(|hz| hz as f32);
            let reserved = field(item, "reserved").and_then(Option::<&[JsonValue]>::from);
            let inset = |idx: usize| {
                reserved
                    .and_then(|arr| arr.get(idx))
                    .and_then(Option::<i64>::from)
                    .unwrap_or(0)
                    .max(0) as u32
            };
            let (inset_left, inset_top, inset_right, inset_bottom) =
                (inset(0), inset(1), inset(2), inset(3));
            let is_primary = field(item, "focused").and_then(Option::<bool>::from) == Some(true);

            snapshots.push(DisplaySnapshot {
                id: DisplayId(format!("hyprland:{name}")),
                name: DisplayName(description.to_string()),
                bounds: DisplayBounds {
                    x,
                    y,
                    width,
                    height,
                },
                work_area: DisplayWorkArea {
                    x: x.saturating_add(inset_left as i32),
                    y: y.saturating_add(inset_top as i32),
                    width: width.saturating_sub(inset_left.saturating_add(inset_right)),
                    height: height.saturating_sub(inset_top.saturating_add(inset_bottom)),
                },
                scale_factor: DisplayScaleFactor(scale),
                refresh_rate: DisplayRefreshRate(refresh),
                is_primary,
            });
        }
        if !snapshots.is_empty() && !snapshots.iter().any(|snap| snap.is_primary) {
            if let Some(origin) = snapshots
                .iter_mut()
                .find(|snap| snap.bounds.x == 0 && snap.bounds.y == 0)
            {
                origin.is_primary = true;
            } else {
                snapshots[0].is_primary = true;
            }
        }
        Ok(Self(snapshots))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct SwayOutputs(pub(crate) Vec<DisplaySnapshot>);

impl TryFrom<&str> for SwayOutputs {
    type Error = String;

    fn try_from(raw: &str) -> Result<Self, Self::Error> {
        let field: for<'a> fn(&'a JsonValue, &str) -> Option<&'a JsonValue> =
            |value, key| match value {
                JsonValue::Object(entries) => {
                    entries.iter().find_map(|(k, v)| (k == key).then_some(v))
                }
                _ => None,
            };
        let root = JsonValue::try_from(raw)?;
        let outputs = Option::<&[JsonValue]>::from(&root)
            .ok_or_else(|| "swaymsg output must be a json array".to_string())?;
        let mut snapshots = Vec::new();
        for item in outputs {
            if field(item, "active").and_then(Option::<bool>::from) != Some(true) {
                continue;
            }
            let Some(name) = field(item, "name").and_then(Option::<&str>::from) else {
                continue;
            };
            let make = field(item, "make")
                .and_then(Option::<&str>::from)
                .unwrap_or("")
                .trim();
            let model = field(item, "model")
                .and_then(Option::<&str>::from)
                .unwrap_or("")
                .trim();
            let friendly = match (make.is_empty(), model.is_empty()) {
                (false, false) => format!("{make} {model}"),
                (false, true) => make.to_string(),
                (true, false) => model.to_string(),
                (true, true) => name.to_string(),
            };
            let rect = field(item, "rect");
            let current_mode = field(item, "current_mode");
            let x = rect
                .and_then(|r| field(r, "x"))
                .and_then(Option::<i64>::from)
                .unwrap_or(0) as i32;
            let y = rect
                .and_then(|r| field(r, "y"))
                .and_then(Option::<i64>::from)
                .unwrap_or(0) as i32;
            let width = rect
                .and_then(|r| field(r, "width"))
                .or_else(|| current_mode.and_then(|m| field(m, "width")))
                .and_then(Option::<i64>::from)
                .unwrap_or(0)
                .max(0) as u32;
            let height = rect
                .and_then(|r| field(r, "height"))
                .or_else(|| current_mode.and_then(|m| field(m, "height")))
                .and_then(Option::<i64>::from)
                .unwrap_or(0)
                .max(0) as u32;
            let scale = field(item, "scale")
                .and_then(Option::<f64>::from)
                .filter(|&value| value.is_finite() && value > 0.0)
                .unwrap_or(1.0) as f32;
            let refresh = current_mode
                .and_then(|m| field(m, "refresh"))
                .and_then(Option::<f64>::from)
                .filter(|&hz| hz.is_finite() && hz > 0.0)
                .map(|raw_hz| {
                    if raw_hz > 1000.0 {
                        (raw_hz / 1000.0) as f32
                    } else {
                        raw_hz as f32
                    }
                });
            let is_primary = field(item, "primary").and_then(Option::<bool>::from) == Some(true)
                || field(item, "focused").and_then(Option::<bool>::from) == Some(true);

            snapshots.push(DisplaySnapshot {
                id: DisplayId(format!("sway:{name}")),
                name: DisplayName(friendly),
                bounds: DisplayBounds {
                    x,
                    y,
                    width,
                    height,
                },
                work_area: DisplayWorkArea {
                    x,
                    y,
                    width,
                    height,
                },
                scale_factor: DisplayScaleFactor(scale),
                refresh_rate: DisplayRefreshRate(refresh),
                is_primary,
            });
        }
        if !snapshots.is_empty() && !snapshots.iter().any(|snap| snap.is_primary) {
            snapshots[0].is_primary = true;
        }
        Ok(Self(snapshots))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct XrandrGeometry(DisplayBounds);

impl TryFrom<&str> for XrandrGeometry {
    type Error = ();

    fn try_from(token: &str) -> Result<Self, Self::Error> {
        let (width_str, rest) = token.split_once('x').ok_or(())?;
        let width: u32 = width_str.parse().map_err(|_| ())?;
        let x_sign_pos = rest.find(['+', '-']).ok_or(())?;
        let height: u32 = rest.get(..x_sign_pos).ok_or(())?.parse().map_err(|_| ())?;
        let after_height = rest.get(x_sign_pos..).ok_or(())?;
        let y_sign_pos = after_height
            .get(1..)
            .ok_or(())?
            .find(['+', '-'])
            .ok_or(())?
            + 1;
        let x: i32 = after_height
            .get(..y_sign_pos)
            .ok_or(())?
            .parse()
            .map_err(|_| ())?;
        let y: i32 = after_height
            .get(y_sign_pos..)
            .ok_or(())?
            .parse()
            .map_err(|_| ())?;
        Ok(Self(DisplayBounds {
            x,
            y,
            width,
            height,
        }))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct XrandrOutput(pub(crate) Vec<DisplaySnapshot>);

impl From<&str> for XrandrOutput {
    fn from(raw: &str) -> Self {
        let mut snapshots: Vec<DisplaySnapshot> = Vec::new();
        let mut active_index: Option<usize> = None;

        for line in raw.lines() {
            if line.starts_with(' ') || line.starts_with('\t') {
                let Some(idx) = active_index else {
                    continue;
                };
                if snapshots[idx].refresh_rate.0.is_some() {
                    continue;
                }
                for token in line.split_whitespace().skip(1) {
                    if token.contains('*') {
                        let cleaned = token.trim_end_matches(['*', '+']);
                        if let Ok(hz) = cleaned.parse::<f32>()
                            && hz.is_finite()
                            && hz > 0.0
                        {
                            snapshots[idx].refresh_rate = DisplayRefreshRate(Some(hz));
                            break;
                        }
                    }
                }
                continue;
            }

            active_index = None;
            let mut parts = line.split_whitespace();
            let Some(name) = parts.next() else {
                continue;
            };
            if parts.next() != Some("connected") {
                continue;
            }
            let mut is_primary = false;
            let mut geometry: Option<DisplayBounds> = None;
            for token in parts {
                if token == "primary" {
                    is_primary = true;
                } else if geometry.is_none()
                    && let Ok(parsed) = XrandrGeometry::try_from(token)
                {
                    geometry = Some(parsed.0);
                    break;
                }
            }
            let Some(bounds) = geometry else {
                continue;
            };
            active_index = Some(snapshots.len());
            snapshots.push(DisplaySnapshot {
                id: DisplayId(format!("x11:{name}")),
                name: DisplayName(name.to_string()),
                bounds,
                work_area: DisplayWorkArea {
                    x: bounds.x,
                    y: bounds.y,
                    width: bounds.width,
                    height: bounds.height,
                },
                scale_factor: DisplayScaleFactor(1.0),
                refresh_rate: DisplayRefreshRate(None),
                is_primary,
            });
        }
        if !snapshots.is_empty() && !snapshots.iter().any(|snap| snap.is_primary) {
            snapshots[0].is_primary = true;
        }
        Self(snapshots)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct DrmConnectorRecord {
    pub(crate) connector: String,
    pub(crate) status: String,
    pub(crate) enabled: Option<String>,
    pub(crate) modes: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct DrmDisplayList(pub(crate) Vec<DisplaySnapshot>);

impl From<&[DrmConnectorRecord]> for DrmDisplayList {
    fn from(records: &[DrmConnectorRecord]) -> Self {
        let mut snapshots = Vec::new();
        let mut cursor_x: i32 = 0;

        for record in records {
            if record.status.trim() != "connected" {
                continue;
            }
            if record
                .enabled
                .as_deref()
                .is_some_and(|val| val.trim() == "disabled")
            {
                continue;
            }
            let Some(first_mode) = record
                .modes
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty())
            else {
                continue;
            };
            let Some((width_str, rest)) = first_mode.split_once('x') else {
                continue;
            };
            let Ok(width) = width_str.parse::<u32>() else {
                continue;
            };
            let height_digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            let Ok(height) = height_digits.parse::<u32>() else {
                continue;
            };
            let tail = rest.strip_prefix(&height_digits).unwrap_or("");
            let refresh = tail
                .trim_start_matches(['@', 'p', 'i'])
                .parse::<f32>()
                .ok()
                .filter(|&hz| hz.is_finite() && hz > 0.0);

            let bounds = DisplayBounds {
                x: cursor_x,
                y: 0,
                width,
                height,
            };
            cursor_x = cursor_x.saturating_add(width as i32);
            snapshots.push(DisplaySnapshot {
                id: DisplayId(format!("drm:{}", record.connector)),
                name: DisplayName(record.connector.clone()),
                bounds,
                work_area: DisplayWorkArea {
                    x: bounds.x,
                    y: bounds.y,
                    width: bounds.width,
                    height: bounds.height,
                },
                scale_factor: DisplayScaleFactor(1.0),
                refresh_rate: DisplayRefreshRate(refresh),
                is_primary: snapshots.is_empty(),
            });
        }
        Self(snapshots)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_wlr_randr_json_outputs() {
        let json = r#"[
            {
                "name": "DP-1",
                "description": "Dell U2720Q",
                "enabled": true,
                "position": { "x": 0, "y": 0 },
                "scale": 2.0,
                "modes": [
                    { "width": 3840, "height": 2160, "refresh": 60.0, "current": true }
                ]
            },
            {
                "name": "HDMI-A-1",
                "enabled": false,
                "position": { "x": 3840, "y": 0 },
                "scale": 1.0,
                "modes": []
            }
        ]"#;
        let parsed = WlrRandrOutput::try_from(json).expect("parse wlr-randr").0;
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].id, DisplayId("wayland:DP-1".to_string()));
        assert_eq!(parsed[0].name, DisplayName("Dell U2720Q".to_string()));
        assert_eq!(parsed[0].bounds.width, 3840);
        assert_eq!(parsed[0].scale_factor, DisplayScaleFactor(2.0));
        assert_eq!(parsed[0].refresh_rate, DisplayRefreshRate(Some(60.0)));
        assert!(parsed[0].is_primary);
    }

    #[test]
    fn parses_hyprctl_json_with_reserved_work_area() {
        let json = r#"[
            {
                "name": "eDP-1",
                "description": "Built-in Panel",
                "width": 2560,
                "height": 1600,
                "refreshRate": 120.0,
                "x": 0,
                "y": 0,
                "scale": 1.5,
                "focused": true,
                "disabled": false,
                "reserved": [0, 32, 0, 16]
            }
        ]"#;
        let parsed = HyprctlMonitorsOutput::try_from(json)
            .expect("parse hyprctl")
            .0;
        assert_eq!(parsed.len(), 1);
        assert_eq!(
            parsed[0].work_area,
            DisplayWorkArea {
                x: 0,
                y: 32,
                width: 2560,
                height: 1552,
            }
        );
        assert_eq!(parsed[0].scale_factor, DisplayScaleFactor(1.5));
        assert!(parsed[0].is_primary);
    }

    #[test]
    fn parses_swaymsg_json_with_millihertz_refresh() {
        let json = r#"[
            {
                "name": "DP-2",
                "make": "LG",
                "model": "UltraFine",
                "active": true,
                "primary": true,
                "scale": 2.0,
                "rect": { "x": 0, "y": 0, "width": 2560, "height": 1440 },
                "current_mode": { "width": 5120, "height": 2880, "refresh": 59950 }
            },
            {
                "name": "DP-3",
                "active": false
            }
        ]"#;
        let parsed = SwayOutputs::try_from(json).expect("parse swaymsg").0;
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].name, DisplayName("LG UltraFine".to_string()));
        assert_eq!(parsed[0].refresh_rate, DisplayRefreshRate(Some(59.95)));
        assert!(parsed[0].is_primary);
    }

    #[test]
    fn parses_xrandr_query_with_negative_offsets_and_refresh_rate() {
        let sample = "\
Screen 0: minimum 320 x 200, current 4480 x 1440, maximum 16384 x 16384
DP-1 connected primary 2560x1440+0+0 (normal left inverted right x axis y axis) 597mm x 336mm
   2560x1440     59.95 + 144.00*+
HDMI-1 connected 1920x1080-1920+180 left (normal left inverted right x axis y axis)
   1920x1080     60.00*+
DP-2 disconnected (normal left inverted right x axis y axis)
";
        let parsed = XrandrOutput::from(sample).0;
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].id, DisplayId("x11:DP-1".to_string()));
        assert!(parsed[0].is_primary);
        assert_eq!(parsed[0].refresh_rate, DisplayRefreshRate(Some(144.0)));
        assert_eq!(
            parsed[1].bounds,
            DisplayBounds {
                x: -1920,
                y: 180,
                width: 1920,
                height: 1080,
            }
        );
        assert_eq!(parsed[1].refresh_rate, DisplayRefreshRate(Some(60.0)));
    }

    #[test]
    fn parses_drm_sysfs_connector_records() {
        let records = vec![
            DrmConnectorRecord {
                connector: "card0-DP-1".to_string(),
                status: "connected\n".to_string(),
                enabled: Some("enabled\n".to_string()),
                modes: "2560x1440\n1920x1080\n".to_string(),
            },
            DrmConnectorRecord {
                connector: "card0-HDMI-A-1".to_string(),
                status: "disconnected\n".to_string(),
                enabled: Some("disabled\n".to_string()),
                modes: String::new(),
            },
            DrmConnectorRecord {
                connector: "card0-eDP-1".to_string(),
                status: "connected\n".to_string(),
                enabled: None,
                modes: "1920x1080@60\n".to_string(),
            },
        ];
        let parsed = DrmDisplayList::from(records.as_slice()).0;
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].id, DisplayId("drm:card0-DP-1".to_string()));
        assert!(parsed[0].is_primary);
        assert_eq!(parsed[1].bounds.x, 2560);
        assert_eq!(parsed[1].refresh_rate, DisplayRefreshRate(Some(60.0)));
    }
}
