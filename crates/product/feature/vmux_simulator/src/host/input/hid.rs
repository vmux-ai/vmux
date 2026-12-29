use std::time::Duration;

use bevy_ecs::prelude::*;
use serde::Serialize;
use tokio::sync::mpsc::UnboundedSender;

#[cfg(test)]
#[cfg(test)]
use crate::platform::HID_BASE_READ_TIMEOUT;

#[derive(Component)]
pub(crate) struct HidBroker {
    pub(crate) sender: UnboundedSender<HidRequest>,
}

pub(crate) struct HidRequest {
    pub(crate) primitives: Vec<HidPrimitive>,
    pub(crate) fallback: Vec<String>,
    pub(crate) coalescible: bool,
}

impl HidRequest {
    pub(super) fn tap(point: (f32, f32)) -> Self {
        let fallback = [
            "tap",
            "-x",
            &format!("{:.0}", point.0),
            "-y",
            &format!("{:.0}", point.1),
            "--tap-style",
            "physical",
        ];
        Self {
            primitives: vec![
                HidPrimitive::from((HidKind::Down, point)),
                HidPrimitive::from(0.1),
                HidPrimitive::from((HidKind::Up, point)),
            ],
            fallback: fallback.into_iter().map(str::to_owned).collect(),
            coalescible: false,
        }
    }

    pub(super) fn triple_tap(point: (f32, f32)) -> Self {
        let step = format!("tap -x {:.0} -y {:.0}", point.0, point.1);
        let fallback = [
            "batch",
            "--tap-style",
            "physical",
            "--step",
            &step,
            "--step",
            &step,
            "--step",
            &step,
        ];
        let mut primitives = Vec::with_capacity(11);
        for tap in 0..3 {
            primitives.push(HidPrimitive::from((HidKind::Down, point)));
            primitives.push(HidPrimitive::from(0.05));
            primitives.push(HidPrimitive::from((HidKind::Up, point)));
            if tap < 2 {
                primitives.push(HidPrimitive::from(0.05));
            }
        }
        Self {
            primitives,
            fallback: fallback.into_iter().map(str::to_owned).collect(),
            coalescible: false,
        }
    }

    pub(super) fn down(point: (f32, f32)) -> Self {
        Self::from((HidKind::Down, point, "--down", false))
    }

    pub(super) fn move_to(point: (f32, f32)) -> Self {
        Self::from((HidKind::Down, point, "--down", true))
    }

    pub(super) fn up(point: (f32, f32)) -> Self {
        Self::from((HidKind::Up, point, "--up", false))
    }

    pub(super) fn swipe(from: (f32, f32), to: (f32, f32), duration_ms: u32) -> Self {
        let fallback = [
            "swipe".into(),
            "--start-x".into(),
            format!("{:.0}", from.0),
            "--start-y".into(),
            format!("{:.0}", from.1),
            "--end-x".into(),
            format!("{:.0}", to.0),
            "--end-y".into(),
            format!("{:.0}", to.1),
            "--duration".into(),
            format!("{:.3}", f64::from(duration_ms) / 1_000.0),
        ];
        let steps = (duration_ms / 16).clamp(2, 60);
        let delay = f64::from(duration_ms) / f64::from(steps) / 1_000.0;
        let mut primitives = Vec::with_capacity((steps as usize * 2) + 2);
        primitives.push(HidPrimitive::from((HidKind::Down, from)));
        for step in 1..=steps {
            let progress = step as f32 / steps as f32;
            let point = (
                from.0 + (to.0 - from.0) * progress,
                from.1 + (to.1 - from.1) * progress,
            );
            primitives.push(HidPrimitive::from(delay));
            primitives.push(HidPrimitive::from((HidKind::Down, point)));
        }
        primitives.push(HidPrimitive::from((HidKind::Up, to)));
        Self {
            primitives,
            fallback: fallback.into(),
            coalescible: false,
        }
    }
}

impl From<(HidKind, (f32, f32), &str, bool)> for HidRequest {
    fn from((kind, point, flag, coalescible): (HidKind, (f32, f32), &str, bool)) -> Self {
        let fallback = [
            "touch".into(),
            "-x".into(),
            format!("{:.0}", point.0),
            "-y".into(),
            format!("{:.0}", point.1),
            flag.into(),
        ];
        Self {
            primitives: vec![HidPrimitive::from((kind, point))],
            fallback: fallback.into(),
            coalescible,
        }
    }
}

impl From<&HidRequest> for Duration {
    fn from(request: &HidRequest) -> Self {
        let delay_secs: f64 = request
            .primitives
            .iter()
            .filter(|primitive| matches!(primitive.kind, HidKind::Delay))
            .filter_map(|primitive| primitive.duration)
            .filter(|duration| duration.is_finite() && *duration > 0.0)
            .sum();
        Self::try_from_secs_f64(delay_secs).unwrap_or(Self::from_secs(60))
    }
}

#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum HidKind {
    Down,
    Up,
    Delay,
}

#[derive(Serialize)]
pub(crate) struct HidPrimitive {
    kind: HidKind,
    x: Option<f64>,
    y: Option<f64>,
    duration: Option<f64>,
}

impl From<(HidKind, (f32, f32))> for HidPrimitive {
    fn from((kind, point): (HidKind, (f32, f32))) -> Self {
        Self {
            kind,
            x: Some(point.0 as f64),
            y: Some(point.1 as f64),
            duration: None,
        }
    }
}

impl From<f64> for HidPrimitive {
    fn from(duration: f64) -> Self {
        Self {
            kind: HidKind::Delay,
            x: None,
            y: None,
            duration: Some(duration),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Serialize)]
    struct WireRequest {
        primitives: Vec<HidPrimitive>,
    }

    #[test]
    fn live_touch_phases_match_the_broker_protocol() {
        let requests = [
            HidRequest::down((120.0, 240.0)),
            HidRequest::move_to((120.0, 180.0)),
            HidRequest::up((120.0, 180.0)),
        ];
        let kinds: Vec<_> = requests
            .into_iter()
            .map(|request| {
                let json = serde_json::to_value(WireRequest {
                    primitives: request.primitives,
                })
                .expect("request");
                json["primitives"][0]["kind"]
                    .as_str()
                    .expect("kind")
                    .to_string()
            })
            .collect();

        assert_eq!(kinds, ["down", "down", "up"]);
    }

    #[test]
    fn a_tap_holds_before_release() {
        let request = HidRequest::tap((120.0, 240.0));
        let json = serde_json::to_value(WireRequest {
            primitives: request.primitives,
        })
        .expect("request");
        let primitives = json["primitives"].as_array().expect("primitives");

        assert_eq!(primitives[0]["kind"], "down");
        assert_eq!(primitives[1]["kind"], "delay");
        assert_eq!(primitives[1]["duration"], 0.1);
        assert_eq!(primitives[2]["kind"], "up");
    }

    #[test]
    fn a_triple_tap_repeats_at_one_point() {
        let request = HidRequest::triple_tap((120.0, 240.0));
        let json = serde_json::to_value(WireRequest {
            primitives: request.primitives,
        })
        .expect("request");
        let primitives = json["primitives"].as_array().expect("primitives");

        assert_eq!(primitives.len(), 11);
        assert_eq!(
            primitives
                .iter()
                .filter(|primitive| primitive["kind"] == "down")
                .count(),
            3
        );
        assert_eq!(
            primitives
                .iter()
                .filter(|primitive| primitive["kind"] == "up")
                .count(),
            3
        );
        assert!(primitives.iter().all(|primitive| {
            primitive["kind"] == "delay" || (primitive["x"] == 120.0 && primitive["y"] == 240.0)
        }));
    }

    #[test]
    fn a_swipe_starts_and_ends_at_the_requested_points() {
        let request = HidRequest::swipe((12.0, 34.0), (56.0, 78.0), 300);
        let json = serde_json::to_value(WireRequest {
            primitives: request.primitives,
        })
        .expect("request");
        let primitives = json["primitives"].as_array().expect("primitives");

        assert_eq!(primitives.first().expect("first")["kind"], "down");
        assert_eq!(primitives.first().expect("first")["x"], 12.0);
        assert_eq!(primitives.last().expect("last")["kind"], "up");
        assert_eq!(primitives.last().expect("last")["x"], 56.0);
        assert!(
            primitives
                .iter()
                .any(|primitive| primitive["kind"] == "delay")
        );
    }

    #[test]
    fn read_timeout_scales_with_primitive_delays_for_long_swipes() {
        let base = HID_BASE_READ_TIMEOUT;
        assert_eq!(
            base.saturating_add(Duration::from(&HidRequest::down((10.0, 20.0)))),
            Duration::from_secs(2)
        );
        let tap_timeout = base.saturating_add(Duration::from(&HidRequest::tap((10.0, 20.0))));
        assert!(tap_timeout >= Duration::from_millis(2_099));
        assert!(tap_timeout <= Duration::from_millis(2_101));

        let long_swipe = base.saturating_add(Duration::from(&HidRequest::swipe(
            (0.0, 0.0),
            (100.0, 100.0),
            5_000,
        )));
        assert!(long_swipe >= Duration::from_millis(6_999));
        assert!(long_swipe <= Duration::from_millis(7_001));

        let max_swipe = base.saturating_add(Duration::from(&HidRequest::swipe(
            (0.0, 0.0),
            (100.0, 100.0),
            10_000,
        )));
        assert!(max_swipe >= Duration::from_millis(11_999));
        assert!(max_swipe <= Duration::from_millis(12_001));
    }
}
