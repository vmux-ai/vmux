use std::io::Cursor;
use std::path::PathBuf;

use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::prelude::{
    Commands, Component, Entity, Has, IntoScheduleConfigs, Message, MessageWriter, Name, Populated,
    PopulatedMessageReader, Query, ResMut, Resource, Single, With, Without,
};
use bevy_window::{PrimaryWindow, Window};
use image::imageops::{self, FilterType};
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use vmux_api::annotation::{AnnotationAnchor, VisualRegion};
use vmux_capture::screenshots::{ScreenshotRequest, ScreenshotResponse};
use vmux_capture::{CropRect, Size, Target};

use super::AnnotationSet;
use super::store::{AnnotationRecord, AnnotationState};
pub use vmux_contract::overlay::AnnotationViewportInset;

const MAX_CONTEXT_EDGE: u32 = 1568;
const ACCENT: Rgba<u8> = Rgba([37, 99, 235, 255]);
const BADGE_RING: Rgba<u8> = Rgba([255, 255, 255, 255]);

const DIGITS_5X7: [[u8; 7]; 10] = [
    [
        0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110,
    ],
    [
        0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
    ],
    [
        0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111,
    ],
    [
        0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110,
    ],
    [
        0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
    ],
    [
        0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110,
    ],
    [
        0b01110, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b01110,
    ],
    [
        0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
    ],
    [
        0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
    ],
    [
        0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100,
    ],
];

pub(super) struct CapturePlugin;

impl Plugin for CapturePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<AnnotationCaptureRequest>()
            .add_message::<ScreenshotRequest>()
            .add_message::<ScreenshotResponse>()
            .init_resource::<CaptureSequence>()
            .add_systems(Update, (enqueue, apply).chain().in_set(AnnotationSet::Sync));
        let world = app.world_mut();
        if world
            .query_filtered::<Entity, (With<AnnotationViewportInset>, Without<Window>)>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((
                Name::new("Annotation viewport inset"),
                AnnotationViewportInset::default(),
            ));
        }
    }
}

#[derive(Message, Clone, Debug)]
pub(super) struct AnnotationCaptureRequest {
    pub(super) annotation_id: String,
    pub(super) number: u32,
    pub(super) region: VisualRegion,
}

#[derive(Component, Clone, Debug)]
struct PendingCapture {
    request_id: [u8; 16],
    annotation_id: String,
    number: u32,
    region: VisualRegion,
    output_dir: PathBuf,
}

#[derive(Resource, Default)]
struct CaptureSequence(u64);

struct RegionCrop<'a>(&'a VisualRegion, Size);

impl From<RegionCrop<'_>> for CropRect {
    fn from(crop: RegionCrop<'_>) -> Self {
        let pane = crop.1;
        let w = pane.width as f32;
        let h = pane.height as f32;
        if crop.0.width_bp == 0 && crop.0.height_bp == 0 {
            let cx = (f32::from(crop.0.x_bp.min(10_000)) / 10_000.0) * w;
            let cy = (f32::from(crop.0.y_bp.min(10_000)) / 10_000.0) * h;
            let box_w = (w * 0.24).max(120.0);
            let box_h = (h * 0.18).max(90.0);
            return Self::from((cx - box_w * 0.5, cy - box_h * 0.5, box_w, box_h, pane));
        }
        let pad_x = w * 0.04;
        let pad_y = h * 0.04;
        let left = (f32::from(crop.0.x_bp.min(10_000)) / 10_000.0) * w - pad_x;
        let top = (f32::from(crop.0.y_bp.min(10_000)) / 10_000.0) * h - pad_y;
        let box_w = (f32::from(crop.0.width_bp.min(10_000)) / 10_000.0) * w + pad_x * 2.0;
        let box_h = (f32::from(crop.0.height_bp.min(10_000)) / 10_000.0) * h + pad_y * 2.0;
        Self::from((left, top, box_w, box_h, pane))
    }
}

struct ContextMarkerPainter<'a> {
    img: RgbaImage,
    region: &'a VisualRegion,
    number: u32,
}

impl From<ContextMarkerPainter<'_>> for RgbaImage {
    fn from(mut painter: ContextMarkerPainter<'_>) -> Self {
        let (w, h) = painter.img.dimensions();
        let (iw, ih) = (w as i32, h as i32);
        let x0 =
            ((f32::from(painter.region.x_bp.min(10_000)) / 10_000.0) * w as f32).round() as i32;
        let y0 =
            ((f32::from(painter.region.y_bp.min(10_000)) / 10_000.0) * h as f32).round() as i32;
        if painter.region.width_bp > 0 && painter.region.height_bp > 0 {
            let bw = ((f32::from(painter.region.width_bp.min(10_000)) / 10_000.0) * w as f32)
                .round()
                .max(8.0) as i32;
            let bh = ((f32::from(painter.region.height_bp.min(10_000)) / 10_000.0) * h as f32)
                .round()
                .max(8.0) as i32;
            for t in 0..3 {
                for px in (x0 - t)..=(x0 + bw + t) {
                    for py in [y0 - t, y0 + bh + t] {
                        if px >= 0 && px < iw && py >= 0 && py < ih {
                            painter.img.put_pixel(px as u32, py as u32, ACCENT);
                        }
                    }
                }
                for py in (y0 - t)..=(y0 + bh + t) {
                    for px in [x0 - t, x0 + bw + t] {
                        if px >= 0 && px < iw && py >= 0 && py < ih {
                            painter.img.put_pixel(px as u32, py as u32, ACCENT);
                        }
                    }
                }
            }
        }
        let radius = (w.min(h) / 36).clamp(11, 22) as i32;
        for (r, color) in [(radius + 2, BADGE_RING), (radius, ACCENT)] {
            let r2 = r * r;
            for dy in -r..=r {
                for dx in -r..=r {
                    if dx * dx + dy * dy <= r2 {
                        let (px, py) = (x0 + dx, y0 + dy);
                        if px >= 0 && px < iw && py >= 0 && py < ih {
                            painter.img.put_pixel(px as u32, py as u32, color);
                        }
                    }
                }
            }
        }
        let scale = (radius / 8).max(1);
        let text = painter.number.to_string();
        let glyphs: Vec<usize> = text
            .bytes()
            .filter_map(|b| b.checked_sub(b'0').map(usize::from))
            .filter(|&d| d < 10)
            .collect();
        let total_w = (glyphs.len() as i32 * 6 - 1).max(0) * scale;
        let start_x = x0 - total_w / 2;
        let start_y = y0 - (7 * scale) / 2;
        for (idx, digit) in glyphs.into_iter().enumerate() {
            let gx = start_x + (idx as i32 * 6) * scale;
            for (row, bits) in DIGITS_5X7[digit].iter().enumerate() {
                for col in 0..5 {
                    if (bits >> (4 - col)) & 1 == 0 {
                        continue;
                    }
                    for sy in 0..scale {
                        for sx in 0..scale {
                            let px = gx + col * scale + sx;
                            let py = start_y + row as i32 * scale + sy;
                            if px >= 0 && px < iw && py >= 0 && py < ih {
                                painter.img.put_pixel(px as u32, py as u32, BADGE_RING);
                            }
                        }
                    }
                }
            }
        }
        painter.img
    }
}

fn enqueue(
    mut requests: PopulatedMessageReader<AnnotationCaptureRequest>,
    windows: Query<(
        Entity,
        &Window,
        Has<PrimaryWindow>,
        Option<&AnnotationViewportInset>,
    )>,
    fallback_insets: Query<&AnnotationViewportInset, Without<Window>>,
    state: Single<&AnnotationState>,
    mut sequence: ResMut<CaptureSequence>,
    mut screenshots: MessageWriter<ScreenshotRequest>,
    mut commands: Commands,
) {
    if !vmux_profile::Product::SCREEN {
        for _ in requests.read() {}
        return;
    }
    let Some((window_entity, window, _, window_inset)) = windows
        .iter()
        .find(|(_, window, _, _)| window.focused)
        .or_else(|| windows.iter().find(|(_, _, primary, _)| *primary))
        .or_else(|| windows.iter().next())
    else {
        for _ in requests.read() {}
        return;
    };
    let width = window.physical_width().max(1);
    let height = window.physical_height().max(1);
    let size = Size::from((width, height));
    let scale_f32 = window.scale_factor().max(1.0);
    let scale = f64::from(scale_f32);
    let viewport_inset = window_inset
        .copied()
        .or_else(|| fallback_insets.iter().next().copied())
        .unwrap_or_default();
    let img_w = size.width as f32;
    let img_h = size.height as f32;
    let ox = (viewport_inset.left_px.max(0.0) * scale_f32).min(img_w);
    let oy = (viewport_inset.top_px.max(0.0) * scale_f32).min(img_h);
    let rx = (viewport_inset.right_px.max(0.0) * scale_f32).min(img_w);
    let by = (viewport_inset.bottom_px.max(0.0) * scale_f32).min(img_h);
    let pane_crop = CropRect::from((
        ox,
        oy,
        (img_w - ox - rx).max(1.0),
        (img_h - oy - by).max(1.0),
        size,
    ));
    let output_dir = state
        .store_root
        .clone()
        .unwrap_or_else(|| {
            PathBuf::from(vmux_profile::StateDirectory(&vmux_profile::Paths::from(())))
                .join("annotations")
        })
        .join("crops");
    for req in requests.read() {
        sequence.0 = sequence.0.wrapping_add(1);
        let mut request_id = [0u8; 16];
        request_id[..8].copy_from_slice(&sequence.0.to_be_bytes());
        request_id[8..].copy_from_slice(b"vmux-ann");
        screenshots.write(ScreenshotRequest {
            request_id,
            target: Target {
                window: window_entity,
                size,
                scale,
                crop: Some(pane_crop),
            },
            output_dir: output_dir.clone(),
        });
        commands.spawn(PendingCapture {
            request_id,
            annotation_id: req.annotation_id.clone(),
            number: req.number,
            region: req.region.clone(),
            output_dir: output_dir.clone(),
        });
    }
}

fn apply(
    mut responses: PopulatedMessageReader<ScreenshotResponse>,
    pending: Populated<(Entity, &PendingCapture)>,
    mut records: Query<&mut AnnotationRecord>,
    mut state: Single<&mut AnnotationState>,
    mut commands: Commands,
) {
    for response in responses.read() {
        let Some((pending_entity, entry)) = pending
            .iter()
            .find(|(_, item)| item.request_id == response.request_id)
        else {
            continue;
        };
        let annotation_id = entry.annotation_id.clone();
        let number = entry.number;
        let region = entry.region.clone();
        let output_dir = entry.output_dir.clone();
        commands.entity(pending_entity).despawn();
        let Ok(captured) = &response.result else {
            continue;
        };
        let fallback_crop = PathBuf::from(&captured.path).to_string_lossy().into_owned();
        let rendered = (|| -> Option<(String, String)> {
            let decoded = image::load_from_memory_with_format(&captured.png, ImageFormat::Png)
                .ok()?
                .to_rgba8();
            let (pw, ph) = decoded.dimensions();
            if pw == 0 || ph == 0 {
                return None;
            }
            let crop_rect = CropRect::from(RegionCrop(&region, Size::from((pw, ph))));
            let tight =
                imageops::crop_imm(&decoded, crop_rect.x, crop_rect.y, crop_rect.w, crop_rect.h)
                    .to_image();
            let annotated = RgbaImage::from(ContextMarkerPainter {
                img: decoded,
                region: &region,
                number,
            });
            let safe_id: String = annotation_id
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
            let crop_path = output_dir.join(format!("{safe_id}-crop.png"));
            let context_path = output_dir.join(format!("{safe_id}-context.png"));
            for (img, path) in [(&tight, &crop_path), (&annotated, &context_path)] {
                let size = Size::from((Size::from((img.width(), img.height())), MAX_CONTEXT_EDGE));
                let dynimg = DynamicImage::ImageRgba8(img.clone());
                let scaled = if (size.width, size.height) == (img.width(), img.height()) {
                    dynimg
                } else {
                    dynimg.resize_exact(size.width, size.height, FilterType::Lanczos3)
                };
                let mut buf = Cursor::new(Vec::new());
                scaled.write_to(&mut buf, ImageFormat::Png).ok()?;
                vmux_path::AtomicPublication::from((
                    path.as_path(),
                    buf.into_inner().as_slice(),
                    0o644,
                ))
                .result
                .ok()?;
            }
            Some((
                crop_path.to_string_lossy().into_owned(),
                context_path.to_string_lossy().into_owned(),
            ))
        })();
        let (crop_path, context_path) = match rendered {
            Some((crop, context)) => (crop, Some(context)),
            None => (fallback_crop, None),
        };
        for mut record in &mut records {
            if record.item.id != annotation_id {
                continue;
            }
            match &mut record.item.anchor {
                AnnotationAnchor::VisualRegion { region, .. }
                | AnnotationAnchor::ImageRegion { region, .. }
                | AnnotationAnchor::BrowserElement { region, .. } => {
                    region.crop_path = Some(crop_path.clone());
                    region.context_path = context_path.clone();
                    state.dirty_store = true;
                    state.dirty_ui = true;
                }
                AnnotationAnchor::DiffLine { .. } | AnnotationAnchor::CodeRange { .. } => {}
            }
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use vmux_api::annotation::AnnotationCreateRequest;
    use vmux_capture::screenshots::CapturedScreenshot;
    use vmux_ecs::UiEvent;

    #[test]
    fn region_crop_expands_pins_and_clamps_boxes() {
        let image = Size::from((1000, 800));
        let pin = VisualRegion {
            x_bp: 5000,
            y_bp: 5000,
            width_bp: 0,
            height_bp: 0,
            crop_path: None,
            context_path: None,
        };
        let pin_crop = CropRect::from(RegionCrop(&pin, image));
        assert_eq!(pin_crop.w, 240);
        assert_eq!(pin_crop.h, 144);

        let edge_box = VisualRegion {
            x_bp: 9000,
            y_bp: 9000,
            width_bp: 2000,
            height_bp: 2000,
            crop_path: None,
            context_path: None,
        };
        let box_crop = CropRect::from(RegionCrop(&edge_box, image));
        assert!(box_crop.x + box_crop.w <= image.width);
        assert!(box_crop.y + box_crop.h <= image.height);
    }

    #[test]
    fn screenshot_response_writes_tight_crop_and_numbered_context_png() {
        let (mut app, dir) = super::super::test_app("vmux-ann-capture", "cap-space");
        app.world_mut().spawn((Window::default(), PrimaryWindow));
        app.update();

        app.world_mut().trigger(UiEvent {
            page: Entity::PLACEHOLDER,
            payload: AnnotationCreateRequest {
                anchor: AnnotationAnchor::VisualRegion {
                    url: "file:///tmp/mockup.png".into(),
                    title: "mockup.png".into(),
                    page_kind: "editor".into(),
                    region: VisualRegion {
                        x_bp: 2500,
                        y_bp: 3000,
                        width_bp: 1500,
                        height_bp: 1200,
                        crop_path: None,
                        context_path: None,
                    },
                },
                body: "Match card blur".into(),
            },
        });
        app.update();

        let base_img = RgbaImage::from_pixel(400, 300, Rgba([245, 245, 245, 255]));
        let mut raw_buf = Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(base_img)
            .write_to(&mut raw_buf, ImageFormat::Png)
            .unwrap();
        let raw_png = raw_buf.into_inner();
        let pending_id = {
            let mut q = app.world_mut().query::<&PendingCapture>();
            q.single(app.world()).unwrap().request_id
        };
        app.world_mut().write_message(ScreenshotResponse {
            request_id: pending_id,
            result: Ok(CapturedScreenshot {
                path: dir.path().join("crops/shot-1.png"),
                png: raw_png,
                width: 400,
                height: 300,
            }),
        });
        app.update();

        let mut records = app.world_mut().query::<&AnnotationRecord>();
        let rec = records.single(app.world()).unwrap();
        match &rec.item.anchor {
            AnnotationAnchor::VisualRegion { region, .. } => {
                let crop = region.crop_path.as_deref().expect("crop_path");
                let context = region.context_path.as_deref().expect("context_path");
                assert!(crop.ends_with("-crop.png"));
                assert!(context.ends_with("-context.png"));
                let ctx_bytes = Vec::<u8>::try_from(vmux_path::BoundedRegular(
                    Path::new(context),
                    4 * 1024 * 1024,
                ))
                .unwrap();
                let ctx_img = image::load_from_memory_with_format(&ctx_bytes, ImageFormat::Png)
                    .unwrap()
                    .to_rgba8();
                assert_eq!(ctx_img.dimensions(), (400, 300));
                assert!(ctx_img.pixels().any(|p| *p == ACCENT));
            }
            other => panic!("unexpected anchor: {other:?}"),
        }
    }
}
