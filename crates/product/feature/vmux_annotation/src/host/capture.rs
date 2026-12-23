use std::io::Cursor;
use std::path::{Path, PathBuf};

use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::prelude::{
    Commands, Component, Entity, Has, IntoScheduleConfigs, Message, MessageReader, MessageWriter,
    Query, Res, ResMut, Resource, Single,
};
use bevy_ecs::schedule::common_conditions::{any_with_component, on_message};
use bevy_window::{PrimaryWindow, Window};
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use vmux_api::annotation::{AnnotationAnchor, VisualRegion};
use vmux_capture::screenshots::{CaptureScreenshotRequest, CaptureScreenshotResponse};
use vmux_capture::{CaptureSize, CaptureTarget, CropRect};

use super::AnnotationSet;
use super::store::{AnnotationRecord, AnnotationState};
pub use vmux_ecs::overlay::AnnotationViewportInset;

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
            .add_message::<CaptureScreenshotRequest>()
            .add_message::<CaptureScreenshotResponse>()
            .init_resource::<CaptureSequence>()
            .init_resource::<AnnotationViewportInset>()
            .add_systems(
                Update,
                (
                    enqueue.run_if(on_message::<AnnotationCaptureRequest>),
                    apply
                        .run_if(on_message::<CaptureScreenshotResponse>)
                        .run_if(any_with_component::<PendingCapture>),
                )
                    .chain()
                    .in_set(AnnotationSet::Sync),
            );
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

struct RegionCrop<'a>(&'a VisualRegion);

impl RegionCrop<'_> {
    fn pane_rect(image: CaptureSize, inset: AnnotationViewportInset, scale: f32) -> CropRect {
        let img_w = image.width as f32;
        let img_h = image.height as f32;
        let scale = scale.max(1.0);
        let ox = (inset.left_px.max(0.0) * scale).min(img_w);
        let oy = (inset.top_px.max(0.0) * scale).min(img_h);
        let rx = (inset.right_px.max(0.0) * scale).min(img_w);
        let by = (inset.bottom_px.max(0.0) * scale).min(img_h);
        let w = (img_w - ox - rx).max(1.0);
        let h = (img_h - oy - by).max(1.0);
        CropRect::clamp(ox, oy, w, h, image)
    }

    fn local_crop(self, pane: CaptureSize) -> CropRect {
        let w = pane.width as f32;
        let h = pane.height as f32;
        if self.0.width_bp == 0 && self.0.height_bp == 0 {
            let cx = (f32::from(self.0.x_bp.min(10_000)) / 10_000.0) * w;
            let cy = (f32::from(self.0.y_bp.min(10_000)) / 10_000.0) * h;
            let box_w = (w * 0.24).max(120.0);
            let box_h = (h * 0.18).max(90.0);
            return CropRect::clamp(cx - box_w * 0.5, cy - box_h * 0.5, box_w, box_h, pane);
        }
        let pad_x = w * 0.04;
        let pad_y = h * 0.04;
        let left = (f32::from(self.0.x_bp.min(10_000)) / 10_000.0) * w - pad_x;
        let top = (f32::from(self.0.y_bp.min(10_000)) / 10_000.0) * h - pad_y;
        let box_w = (f32::from(self.0.width_bp.min(10_000)) / 10_000.0) * w + pad_x * 2.0;
        let box_h = (f32::from(self.0.height_bp.min(10_000)) / 10_000.0) * h + pad_y * 2.0;
        CropRect::clamp(left, top, box_w, box_h, pane)
    }
}

struct ContextMarkerPainter<'a> {
    region: &'a VisualRegion,
    number: u32,
}

impl ContextMarkerPainter<'_> {
    fn render_and_save(
        &self,
        raw_png: &[u8],
        annotation_id: &str,
        output_dir: &Path,
    ) -> Option<(String, String)> {
        let decoded = image::load_from_memory_with_format(raw_png, ImageFormat::Png)
            .ok()?
            .to_rgba8();
        let (pw, ph) = decoded.dimensions();
        if pw == 0 || ph == 0 {
            return None;
        }
        let crop_rect = RegionCrop(self.region).local_crop(CaptureSize::new(pw, ph));
        let tight =
            image::imageops::crop_imm(&decoded, crop_rect.x, crop_rect.y, crop_rect.w, crop_rect.h)
                .to_image();
        let mut annotated = decoded;
        self.paint(&mut annotated);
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
            let size = CaptureSize::new(img.width(), img.height()).downscaled(MAX_CONTEXT_EDGE);
            let dynimg = DynamicImage::ImageRgba8(img.clone());
            let scaled = if (size.width, size.height) == (img.width(), img.height()) {
                dynimg
            } else {
                dynimg.resize_exact(
                    size.width,
                    size.height,
                    image::imageops::FilterType::Lanczos3,
                )
            };
            let mut buf = Cursor::new(Vec::new());
            scaled.write_to(&mut buf, ImageFormat::Png).ok()?;
            vmux_path::AtomicFile::write_with_mode(path, &buf.into_inner(), 0o644).ok()?;
        }
        Some((
            crop_path.to_string_lossy().into_owned(),
            context_path.to_string_lossy().into_owned(),
        ))
    }

    fn paint(&self, img: &mut RgbaImage) {
        let (w, h) = img.dimensions();
        let x0 = ((f32::from(self.region.x_bp.min(10_000)) / 10_000.0) * w as f32).round() as i32;
        let y0 = ((f32::from(self.region.y_bp.min(10_000)) / 10_000.0) * h as f32).round() as i32;
        let mut raster = PixelRasterizer(img);
        if self.region.width_bp > 0 && self.region.height_bp > 0 {
            let bw = ((f32::from(self.region.width_bp.min(10_000)) / 10_000.0) * w as f32)
                .round()
                .max(8.0) as i32;
            let bh = ((f32::from(self.region.height_bp.min(10_000)) / 10_000.0) * h as f32)
                .round()
                .max(8.0) as i32;
            raster.rect(x0, y0, bw, bh, 3, ACCENT);
        }
        let radius = (w.min(h) / 36).clamp(11, 22) as i32;
        raster.circle(x0, y0, radius + 2, BADGE_RING);
        raster.circle(x0, y0, radius, ACCENT);
        raster.number(x0, y0, self.number, (radius / 8).max(1));
    }
}

struct PixelRasterizer<'a>(&'a mut RgbaImage);

impl PixelRasterizer<'_> {
    fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, thick: i32, color: Rgba<u8>) {
        let (iw, ih) = (self.0.width() as i32, self.0.height() as i32);
        for t in 0..thick {
            for px in (x - t)..=(x + w + t) {
                for py in [y - t, y + h + t] {
                    if px >= 0 && px < iw && py >= 0 && py < ih {
                        self.0.put_pixel(px as u32, py as u32, color);
                    }
                }
            }
            for py in (y - t)..=(y + h + t) {
                for px in [x - t, x + w + t] {
                    if px >= 0 && px < iw && py >= 0 && py < ih {
                        self.0.put_pixel(px as u32, py as u32, color);
                    }
                }
            }
        }
    }

    fn circle(&mut self, cx: i32, cy: i32, r: i32, color: Rgba<u8>) {
        let (iw, ih) = (self.0.width() as i32, self.0.height() as i32);
        let r2 = r * r;
        for dy in -r..=r {
            for dx in -r..=r {
                if dx * dx + dy * dy <= r2 {
                    let (px, py) = (cx + dx, cy + dy);
                    if px >= 0 && px < iw && py >= 0 && py < ih {
                        self.0.put_pixel(px as u32, py as u32, color);
                    }
                }
            }
        }
    }

    fn number(&mut self, cx: i32, cy: i32, number: u32, scale: i32) {
        let text = number.to_string();
        let glyphs: Vec<usize> = text
            .bytes()
            .filter_map(|b| b.checked_sub(b'0').map(usize::from))
            .filter(|&d| d < 10)
            .collect();
        let total_w = (glyphs.len() as i32 * 6 - 1).max(0) * scale;
        let start_x = cx - total_w / 2;
        let start_y = cy - (7 * scale) / 2;
        let (iw, ih) = (self.0.width() as i32, self.0.height() as i32);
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
                                self.0.put_pixel(px as u32, py as u32, BADGE_RING);
                            }
                        }
                    }
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn enqueue(
    mut requests: MessageReader<AnnotationCaptureRequest>,
    windows: Query<(
        Entity,
        &Window,
        Has<PrimaryWindow>,
        Option<&AnnotationViewportInset>,
    )>,
    fallback_inset: Option<Res<AnnotationViewportInset>>,
    state: Single<&AnnotationState>,
    mut sequence: ResMut<CaptureSequence>,
    mut screenshots: MessageWriter<CaptureScreenshotRequest>,
    mut commands: Commands,
) {
    if !vmux_profile::Product::screen() {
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
    let size = CaptureSize::new(width, height);
    let scale_f32 = window.scale_factor().max(1.0);
    let scale = f64::from(scale_f32);
    let viewport_inset = window_inset
        .copied()
        .or_else(|| fallback_inset.map(|value| *value))
        .unwrap_or_default();
    let pane_crop = RegionCrop::pane_rect(size, viewport_inset, scale_f32);
    let output_dir = state
        .store_root
        .clone()
        .unwrap_or_else(|| {
            vmux_profile::ProfilePaths::current()
                .profile()
                .join("annotations")
        })
        .join("crops");
    for req in requests.read() {
        sequence.0 = sequence.0.wrapping_add(1);
        let mut request_id = [0u8; 16];
        request_id[..8].copy_from_slice(&sequence.0.to_be_bytes());
        request_id[8..].copy_from_slice(b"vmux-ann");
        screenshots.write(CaptureScreenshotRequest {
            request_id,
            target: CaptureTarget {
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
    mut responses: MessageReader<CaptureScreenshotResponse>,
    pending: Query<(Entity, &PendingCapture)>,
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
        let rendered = ContextMarkerPainter {
            region: &region,
            number,
        }
        .render_and_save(&captured.png, &annotation_id, &output_dir);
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
    use crate::ActiveAnnotationSpace;
    use vmux_api::annotation::AnnotationCreateRequest;
    use vmux_capture::screenshots::CapturedScreenshot;
    use vmux_ecs::UiEvent;

    #[test]
    fn region_crop_expands_pins_and_clamps_boxes() {
        let image = CaptureSize::new(1000, 800);
        let pin = VisualRegion {
            x_bp: 5000,
            y_bp: 5000,
            width_bp: 0,
            height_bp: 0,
            crop_path: None,
            context_path: None,
        };
        let pin_crop = RegionCrop(&pin).local_crop(image);
        assert_eq!(pin_crop.w, 240);
        assert_eq!(pin_crop.h, 144);

        let inset = AnnotationViewportInset {
            left_px: 200.0,
            top_px: 50.0,
            right_px: 0.0,
            bottom_px: 0.0,
        };
        let pane = RegionCrop::pane_rect(image, inset, 1.0);
        assert_eq!(pane.x, 200);
        assert_eq!(pane.y, 50);

        let edge_box = VisualRegion {
            x_bp: 9000,
            y_bp: 9000,
            width_bp: 2000,
            height_bp: 2000,
            crop_path: None,
            context_path: None,
        };
        let box_crop = RegionCrop(&edge_box).local_crop(image);
        assert!(box_crop.x + box_crop.w <= image.width);
        assert!(box_crop.y + box_crop.h <= image.height);
    }

    #[test]
    fn screenshot_response_writes_tight_crop_and_numbered_context_png() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            vmux_ecs::UiIpcPlugin,
            vmux_feature::RegistryPlugin,
            crate::AnnotationPlugin,
        ));
        app.world_mut()
            .query::<&mut AnnotationState>()
            .single_mut(app.world_mut())
            .unwrap()
            .store_root = Some(dir.path().to_path_buf());
        app.world_mut()
            .insert_resource(ActiveAnnotationSpace("cap-space".to_string()));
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
        app.world_mut().write_message(CaptureScreenshotResponse {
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
                let ctx_bytes =
                    vmux_path::BoundedFile::read_regular(Path::new(context), 4 * 1024 * 1024)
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
