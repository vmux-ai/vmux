use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;
use std::io::Read;

use flate2::read::ZlibDecoder;
use serde::Deserialize;
use serde_json::Value;

use crate::Result;

use super::qa::SnapshotExpect;

#[derive(Clone, Debug, Default, Deserialize)]
pub(crate) struct StepExpect {
    #[serde(default)]
    pub min_tabs: Option<usize>,
    #[serde(default)]
    pub min_panes: Option<usize>,
    #[serde(default)]
    pub min_stacks: Option<usize>,
    #[serde(default)]
    pub urls_contain: Vec<String>,
    #[serde(default)]
    pub dom_contains: Vec<String>,
    #[serde(default)]
    pub dom_absent: Vec<String>,
    #[serde(default)]
    pub roles_present: Vec<String>,
    #[serde(default)]
    pub zero_errors: bool,
    #[serde(default)]
    pub max_visual_diff: Option<f32>,
}

impl From<&StepExpect> for bool {
    fn from(expect: &StepExpect) -> Self {
        !expect.dom_contains.is_empty()
            || !expect.dom_absent.is_empty()
            || !expect.roles_present.is_empty()
    }
}

impl TryFrom<(&StepExpect, &Value, &str)> for SnapshotExpect {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((expect, snap, label): (&StepExpect, &Value, &str)) -> Result<Self> {
        let tabs = snap.get("tabs").and_then(Value::as_array);
        let tab_count = tabs.map_or(0, Vec::len);
        if let Some(min_tabs) = expect.min_tabs
            && tab_count < min_tabs
        {
            return Err(format!(
                "[{label}] Gate 2 expect failed: expected >= {min_tabs} tabs, got {tab_count}"
            )
            .into());
        }
        let active_root = tabs
            .and_then(|list| {
                list.iter()
                    .find(|t| t.get("is_active").and_then(Value::as_bool) == Some(true))
                    .or_else(|| list.first())
            })
            .and_then(|tab| tab.get("root"));
        let mut panes = 0usize;
        let mut stacks = 0usize;
        let mut urls = Vec::new();
        if let Some(root) = active_root {
            let mut stack = vec![root];
            while let Some(node) = stack.pop() {
                if node.get("kind").and_then(Value::as_str) == Some("pane") {
                    panes += 1;
                    if let Some(list) = node.get("stacks").and_then(Value::as_array) {
                        stacks += list.len();
                        for item in list {
                            if let Some(url) = item.get("url").and_then(Value::as_str) {
                                urls.push(url.to_string());
                            }
                        }
                    }
                }
                if let Some(children) = node.get("children").and_then(Value::as_array) {
                    for child in children.iter().rev() {
                        stack.push(child);
                    }
                }
            }
        }
        if let Some(min_panes) = expect.min_panes
            && panes < min_panes
        {
            return Err(format!(
                "[{label}] Gate 2 expect failed: expected >= {min_panes} panes, got {panes}"
            )
            .into());
        }
        if let Some(min_stacks) = expect.min_stacks
            && stacks < min_stacks
        {
            return Err(format!(
                "[{label}] Gate 2 expect failed: expected >= {min_stacks} stacks, got {stacks}"
            )
            .into());
        }
        for needle in &expect.urls_contain {
            if !urls.iter().any(|url| url.contains(needle.as_str())) {
                return Err(format!(
                    "[{label}] Gate 2 expect failed: no live stack URL contains '{needle}' (active URLs: {urls:?})"
                )
                .into());
            }
        }
        Ok(Self {
            dom_contains: expect.dom_contains.clone(),
            dom_absent: expect.dom_absent.clone(),
            roles_present: expect.roles_present.clone(),
        })
    }
}

pub(crate) const BLANK_DOMINANCE_THRESHOLD: f32 = 0.975;
const MEDIA_WINDOW_ASPECT_RATIO: f64 = 1568.0 / 964.0;
const MEDIA_WINDOW_ASPECT_TOLERANCE: f64 = 0.02;
const MAX_THINKING_SPEED: f64 = 6.0;
const MAX_THINKING_OUTPUT_SEC: f64 = 3.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SegmentKind {
    Thinking,
    Action,
    Hold,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RawSegment {
    pub start_sec: f64,
    pub end_sec: f64,
    pub kind: SegmentKind,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PacedSegment {
    pub start_sec: f64,
    pub end_sec: f64,
    pub speed: f64,
    pub out_duration_sec: f64,
}

#[derive(Clone, Debug)]
pub(crate) struct PacingPlan {
    pub segments: Vec<PacedSegment>,
}

impl From<(&[RawSegment], f64, f64)> for PacingPlan {
    fn from(
        (raw_segments, raw_duration_sec, target_duration_sec): (&[RawSegment], f64, f64),
    ) -> Self {
        let clamped: Vec<RawSegment> = raw_segments
            .iter()
            .copied()
            .filter_map(|seg| {
                let start = seg.start_sec.max(0.0).min(raw_duration_sec);
                let end = seg.end_sec.max(start).min(raw_duration_sec);
                (end - start >= 0.08).then_some(RawSegment {
                    start_sec: start,
                    end_sec: end,
                    kind: seg.kind,
                })
            })
            .collect();
        if clamped.is_empty() {
            let speed = (raw_duration_sec / target_duration_sec.max(1.0)).max(1.0);
            let out_dur = raw_duration_sec / speed;
            return Self {
                segments: vec![PacedSegment {
                    start_sec: 0.0,
                    end_sec: raw_duration_sec,
                    speed,
                    out_duration_sec: out_dur,
                }],
            };
        }
        let mut initial = Vec::with_capacity(clamped.len());
        for seg in &clamped {
            let dur = seg.end_sec - seg.start_sec;
            let speed = match seg.kind {
                SegmentKind::Thinking => {
                    (dur / MAX_THINKING_OUTPUT_SEC).clamp(1.5, MAX_THINKING_SPEED)
                }
                SegmentKind::Action | SegmentKind::Hold => 1.0,
            };
            initial.push(PacedSegment {
                start_sec: seg.start_sec,
                end_sec: seg.end_sec,
                speed,
                out_duration_sec: dur / speed,
            });
        }
        let sum_out: f64 = initial.iter().map(|s| s.out_duration_sec).sum();
        let extra_scale = if sum_out > target_duration_sec.max(4.0) {
            sum_out / target_duration_sec.max(4.0)
        } else {
            1.0
        };
        for seg in &mut initial {
            seg.speed *= extra_scale;
            seg.out_duration_sec = (seg.end_sec - seg.start_sec) / seg.speed;
        }
        Self { segments: initial }
    }
}

pub(crate) struct ChapterMarkScaler<'a>(
    pub(crate) &'a PacingPlan,
    pub(crate) &'a [f64],
    pub(crate) f64,
);

impl From<ChapterMarkScaler<'_>> for Vec<f64> {
    fn from(ChapterMarkScaler(plan, marks, final_dur): ChapterMarkScaler<'_>) -> Self {
        let count = marks.len().max(1);
        let mut scaled = vec![0.0];
        if count == 1 {
            return scaled;
        }
        let max_last = (final_dur - 1.5).max(0.5);
        for (idx, &mark) in marks.iter().enumerate().skip(1) {
            let remaining = (count - 1 - idx) as f64;
            let prev = *scaled.last().unwrap_or(&0.0);
            let min_step = ((max_last - prev) / (remaining + 1.0)).clamp(0.1, 1.0);
            let max_allowed = (max_last - remaining * 0.5).max(prev + 0.1);
            let mut out_cursor = 0.0;
            let mut mapped = None;
            for seg in &plan.segments {
                if mark <= seg.start_sec {
                    mapped = Some(out_cursor);
                    break;
                }
                if mark < seg.end_sec {
                    mapped = Some(out_cursor + (mark - seg.start_sec) / seg.speed);
                    break;
                }
                out_cursor += seg.out_duration_sec;
            }
            let mapped = mapped.unwrap_or(out_cursor);
            let clamped = mapped.max(prev + min_step).min(max_allowed);
            let rounded =
                ((clamped * 10.0).round() / 10.0).max(((prev + 0.1) * 10.0).round() / 10.0);
            scaled.push(rounded);
        }
        scaled
    }
}

impl fmt::Display for PacingPlan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let max_width = f.width().unwrap_or(1440);
        let mut parts = Vec::with_capacity(self.segments.len() + 1);
        let mut concat_inputs = String::new();
        for (idx, seg) in self.segments.iter().enumerate() {
            parts.push(format!(
                "[0:v]trim=start={:.3}:end={:.3},setpts=(PTS-STARTPTS)/{:.4}[v{idx}]",
                seg.start_sec, seg.end_sec, seg.speed
            ));
            concat_inputs.push_str(&format!("[v{idx}]"));
        }
        parts.push(format!(
            "{concat_inputs}concat=n={}:v=1:a=0,scale='min({max_width},iw)':-2:flags=lanczos[vout]",
            self.segments.len()
        ));
        f.write_str(&parts.join(";"))
    }
}

struct PngUnfilter(Vec<u8>);

impl TryFrom<(&[u8], usize, usize, usize, usize)> for PngUnfilter {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (raw, height, stride, channels, expected_pixels): (&[u8], usize, usize, usize, usize),
    ) -> Result<Self> {
        let mut pixels = vec![0u8; expected_pixels];
        for y in 0..height {
            let filter = raw[y * (stride + 1)];
            let src = &raw[y * (stride + 1) + 1..y * (stride + 1) + 1 + stride];
            for x in 0..stride {
                let a = if x >= channels {
                    pixels[y * stride + x - channels]
                } else {
                    0
                };
                let b = if y > 0 {
                    pixels[(y - 1) * stride + x]
                } else {
                    0
                };
                let c = if y > 0 && x >= channels {
                    pixels[(y - 1) * stride + x - channels]
                } else {
                    0
                };
                let pred = match filter {
                    0 => 0,
                    1 => a,
                    2 => b,
                    3 => ((u16::from(a) + u16::from(b)) / 2) as u8,
                    4 => {
                        let (ia, ib, ic) = (i32::from(a), i32::from(b), i32::from(c));
                        let p = ia + ib - ic;
                        let (pa, pb, pc) = ((p - ia).abs(), (p - ib).abs(), (p - ic).abs());
                        if pa <= pb && pa <= pc {
                            a
                        } else if pb <= pc {
                            b
                        } else {
                            c
                        }
                    }
                    other => return Err(format!("unsupported PNG filter {other}").into()),
                };
                pixels[y * stride + x] = src[x].wrapping_add(pred);
            }
        }
        Ok(Self(pixels))
    }
}

pub(crate) struct PngSurface {
    pub width: usize,
    pub height: usize,
    pub channels: usize,
    pub pixels: Vec<u8>,
}

impl TryFrom<&[u8]> for PngSurface {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < 33 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" {
            return Err("invalid PNG header".into());
        }
        let (mut offset, mut width, mut height, mut channels) = (8usize, 0usize, 0usize, 0usize);
        let mut idat = Vec::new();
        while offset + 12 <= bytes.len() {
            let len = u32::from_be_bytes([
                bytes[offset],
                bytes[offset + 1],
                bytes[offset + 2],
                bytes[offset + 3],
            ]) as usize;
            let tag = &bytes[offset + 4..offset + 8];
            let Some(end) = offset
                .checked_add(8)
                .and_then(|start| start.checked_add(len))
            else {
                break;
            };
            let Some(next) = end.checked_add(4) else {
                break;
            };
            if next > bytes.len() {
                break;
            }
            let chunk = &bytes[offset + 8..end];
            if tag == b"IHDR" && chunk.len() >= 13 {
                width = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]) as usize;
                height = u32::from_be_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]) as usize;
                channels = match (chunk[8], chunk[9]) {
                    (8, 2) => 3,
                    (8, 6) => 4,
                    _ => return Err("unsupported PNG depth or color type".into()),
                };
            } else if tag == b"IDAT" {
                idat.extend_from_slice(chunk);
            } else if tag == b"IEND" {
                break;
            }
            offset = next;
        }
        if width == 0 || height == 0 || channels == 0 {
            return Err("PNG missing IHDR metadata".into());
        }
        if width > 16_384 || height > 16_384 {
            return Err("PNG dimensions exceed maximum supported size".into());
        }
        let stride = width.checked_mul(channels).ok_or("PNG stride overflow")?;
        let row_bytes = stride.checked_add(1).ok_or("PNG row stride overflow")?;
        let expected_raw = height
            .checked_mul(row_bytes)
            .ok_or("PNG payload size overflow")?;
        let expected_pixels = height
            .checked_mul(stride)
            .ok_or("PNG pixel buffer overflow")?;
        let mut raw = Vec::new();
        ZlibDecoder::new(idat.as_slice())
            .take(expected_raw as u64 + 1)
            .read_to_end(&mut raw)?;
        if raw.len() < expected_raw {
            return Err("truncated PNG IDAT payload".into());
        }
        if raw.len() > expected_raw {
            return Err("oversized PNG IDAT payload".into());
        }
        let pixels =
            PngUnfilter::try_from((raw.as_slice(), height, stride, channels, expected_pixels))?.0;
        Ok(Self {
            width,
            height,
            channels,
            pixels,
        })
    }
}

impl TryFrom<&PngSurface> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(surface: &PngSurface) -> Result<Self> {
        if surface.width == 0 || surface.height == 0 {
            return Err("Gate 2 rejected zero-dimension frame".into());
        }
        let ratio = surface.width as f64 / surface.height as f64;
        let rel_err = (ratio - MEDIA_WINDOW_ASPECT_RATIO).abs() / MEDIA_WINDOW_ASPECT_RATIO;
        if rel_err > MEDIA_WINDOW_ASPECT_TOLERANCE {
            return Err(format!(
                "Gate 2 rejected aspect ratio {}x{} ({ratio:.3}, {:.1}% off .media-window 1568:964) — object-cover would clip bars",
                surface.width,
                surface.height,
                rel_err * 100.0
            )
            .into());
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub(crate) struct BlankRatio(pub(crate) f32);

impl From<(&PngSurface, (f32, f32, f32, f32))> for BlankRatio {
    fn from((surface, region): (&PngSurface, (f32, f32, f32, f32))) -> Self {
        let x0 = (region.0.clamp(0.0, 1.0) * surface.width as f32) as usize;
        let y0 = (region.1.clamp(0.0, 1.0) * surface.height as f32) as usize;
        let x1 = (region.2.clamp(0.0, 1.0) * surface.width as f32) as usize;
        let y1 = (region.3.clamp(0.0, 1.0) * surface.height as f32) as usize;
        if x1 <= x0 || y1 <= y0 {
            return Self(1.0);
        }
        let (sx, sy) = (((x1 - x0) / 80).max(1), ((y1 - y0) / 60).max(1));
        let mut buckets: BTreeMap<(u8, u8, u8), usize> = BTreeMap::new();
        let mut sampled = 0usize;
        for y in (y0..y1).step_by(sy) {
            for x in (x0..x1).step_by(sx) {
                let i = (y * surface.width + x) * surface.channels;
                let key = (
                    surface.pixels[i] >> 2,
                    surface.pixels[i + 1] >> 2,
                    surface.pixels[i + 2] >> 2,
                );
                *buckets.entry(key).or_default() += 1;
                sampled += 1;
            }
        }
        let max_bucket = buckets.values().copied().max().unwrap_or(0);
        Self(if sampled == 0 {
            1.0
        } else {
            max_bucket as f32 / sampled as f32
        })
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use flate2::Compression;
    use flate2::write::ZlibEncoder;

    use super::*;

    fn encode_rgb_png(width: u32, height: u32, pixel_fn: impl Fn(u32, u32) -> [u8; 3]) -> Vec<u8> {
        let mut raw = Vec::new();
        for y in 0..height {
            raw.push(0);
            for x in 0..width {
                raw.extend_from_slice(&pixel_fn(x, y));
            }
        }
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(&raw).unwrap();
        let idat = encoder.finish().unwrap();
        let mut ihdr = Vec::with_capacity(13);
        ihdr.extend_from_slice(&width.to_be_bytes());
        ihdr.extend_from_slice(&height.to_be_bytes());
        ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
        let mut out = Vec::from(&b"\x89PNG\r\n\x1a\n"[..]);
        for (tag, data) in [
            (b"IHDR", ihdr.as_slice()),
            (b"IDAT", idat.as_slice()),
            (b"IEND", &[][..]),
        ] {
            out.extend_from_slice(&(data.len() as u32).to_be_bytes());
            out.extend_from_slice(tag);
            out.extend_from_slice(data);
            out.extend_from_slice(&0u32.to_be_bytes());
        }
        out
    }

    #[test]
    fn png_surface_detects_blank_pane_vs_rendered_content() {
        let blank_png = encode_rgb_png(120, 80, |x, _| {
            if x < 55 {
                [30, 40, 50]
            } else {
                [248, 248, 248]
            }
        });
        let surface = PngSurface::try_from(blank_png.as_slice()).unwrap();
        assert!(
            BlankRatio::from((&surface, (0.5, 0.1, 0.98, 0.95))).0 >= BLANK_DOMINANCE_THRESHOLD
        );

        let rich_png = encode_rgb_png(120, 80, |x, y| {
            let r = ((x * 7 + y * 3) % 255) as u8;
            let g = ((x * 5 + y * 11) % 255) as u8;
            let b = ((x * 13 + y * 2) % 255) as u8;
            [r, g, b]
        });
        let rich = PngSurface::try_from(rich_png.as_slice()).unwrap();
        assert!(BlankRatio::from((&rich, (0.5, 0.1, 0.98, 0.95))).0 < BLANK_DOMINANCE_THRESHOLD);
    }

    #[test]
    fn png_surface_rejects_mismatched_media_window_aspect_ratio() {
        let valid = PngSurface {
            width: 1568,
            height: 964,
            channels: 3,
            pixels: Vec::new(),
        };
        assert!(<()>::try_from(&valid).is_ok());

        let clipped = PngSurface {
            width: 1568,
            height: 1047,
            channels: 3,
            pixels: Vec::new(),
        };
        assert!(<()>::try_from(&clipped).is_err());
    }

    #[test]
    fn step_expect_enforces_tabs_panes_stacks_and_urls() {
        let snap = serde_json::json!({
            "tabs": [
                {
                    "is_active": true,
                    "root": {
                        "kind": "split",
                        "children": [
                            { "kind": "pane", "stacks": [{ "url": "vmux://spaces/" }] },
                            { "kind": "pane", "stacks": [{ "url": "vmux://git/" }, { "url": "file:///router.rs" }] }
                        ]
                    }
                },
                { "is_active": false, "root": { "kind": "pane", "stacks": [] } }
            ]
        });
        let ok = StepExpect {
            min_tabs: Some(2),
            min_panes: Some(2),
            min_stacks: Some(3),
            urls_contain: vec!["vmux://spaces/".into(), "vmux://git/".into()],
            ..Default::default()
        };
        assert!(SnapshotExpect::try_from((&ok, &snap, "layout")).is_ok());

        let missing_url = StepExpect {
            urls_contain: vec!["vmux://workflows/".into()],
            ..Default::default()
        };
        assert!(SnapshotExpect::try_from((&missing_url, &snap, "side-sheet")).is_err());
    }

    #[test]
    fn pacing_plan_compresses_thinking_while_keeping_actions_readable() {
        let segments = vec![
            RawSegment {
                start_sec: 0.0,
                end_sec: 20.0,
                kind: SegmentKind::Thinking,
            },
            RawSegment {
                start_sec: 20.0,
                end_sec: 24.0,
                kind: SegmentKind::Action,
            },
            RawSegment {
                start_sec: 24.0,
                end_sec: 28.0,
                kind: SegmentKind::Action,
            },
        ];
        let plan = PacingPlan::from((segments.as_slice(), 28.0, 22.0));
        assert!(plan.segments[0].out_duration_sec <= 3.6);
        assert!((plan.segments[1].out_duration_sec - 4.0).abs() < 0.05);
        let scaled = Vec::from(ChapterMarkScaler(&plan, &[0.0, 20.0, 24.0], 22.0));
        assert!(scaled[1] < scaled[2]);
        let filter = format!("{plan:1440}");
        assert!(filter.contains("concat=n=3:v=1:a=0"));
    }
}
