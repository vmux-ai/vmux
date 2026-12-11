use std::path::PathBuf;

use bevy::prelude::{
    App, Commands, Component, Entity, Has, IntoScheduleConfigs, Message, MessageReader,
    MessageWriter, Plugin, Query, Res, ResMut, Resource, Update,
};
use bevy::window::{PrimaryWindow, Window};
use vmux_api::annotation::{AnnotationAnchor, VisualRegion};
use vmux_capture::screenshots::{CaptureScreenshotRequest, CaptureScreenshotResponse};
use vmux_capture::{CaptureSize, CaptureTarget, CropRect};

use super::AnnotationSet;
use super::store::{AnnotationRecord, AnnotationState};

pub(super) struct CapturePlugin;

impl Plugin for CapturePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<AnnotationCaptureRequest>()
            .add_message::<CaptureScreenshotRequest>()
            .add_message::<CaptureScreenshotResponse>()
            .init_resource::<CaptureSequence>()
            .init_resource::<AnnotationViewportInset>()
            .add_systems(Update, (enqueue, apply).chain().in_set(AnnotationSet::Sync));
    }
}

#[derive(Resource, Default, Clone, Copy, Debug, PartialEq)]
pub struct AnnotationViewportInset {
    pub left_px: f32,
    pub top_px: f32,
    pub right_px: f32,
    pub bottom_px: f32,
}

#[derive(Message, Clone, Debug)]
pub(super) struct AnnotationCaptureRequest {
    pub(super) annotation_id: String,
    pub(super) region: VisualRegion,
}

#[derive(Component, Clone, Debug)]
struct PendingCapture {
    request_id: [u8; 16],
    annotation_id: String,
}

#[derive(Resource, Default)]
struct CaptureSequence(u64);

struct RegionCrop<'a>(&'a VisualRegion);

impl RegionCrop<'_> {
    fn rect(self, image: CaptureSize, inset: AnnotationViewportInset, scale: f32) -> CropRect {
        let img_w = image.width as f32;
        let img_h = image.height as f32;
        let scale = scale.max(1.0);
        let ox = (inset.left_px.max(0.0) * scale).min(img_w);
        let oy = (inset.top_px.max(0.0) * scale).min(img_h);
        let rx = (inset.right_px.max(0.0) * scale).min(img_w);
        let by = (inset.bottom_px.max(0.0) * scale).min(img_h);
        let w = (img_w - ox - rx).max(1.0);
        let h = (img_h - oy - by).max(1.0);
        if self.0.width_bp == 0 && self.0.height_bp == 0 {
            let cx = ox + (f32::from(self.0.x_bp.min(10_000)) / 10_000.0) * w;
            let cy = oy + (f32::from(self.0.y_bp.min(10_000)) / 10_000.0) * h;
            let box_w = (w * 0.24).max(120.0);
            let box_h = (h * 0.18).max(90.0);
            return CropRect::clamp(cx - box_w * 0.5, cy - box_h * 0.5, box_w, box_h, image);
        }
        let pad_x = w * 0.04;
        let pad_y = h * 0.04;
        let left = ox + (f32::from(self.0.x_bp.min(10_000)) / 10_000.0) * w - pad_x;
        let top = oy + (f32::from(self.0.y_bp.min(10_000)) / 10_000.0) * h - pad_y;
        let box_w = (f32::from(self.0.width_bp.min(10_000)) / 10_000.0) * w + pad_x * 2.0;
        let box_h = (f32::from(self.0.height_bp.min(10_000)) / 10_000.0) * h + pad_y * 2.0;
        CropRect::clamp(left, top, box_w, box_h, image)
    }
}

fn enqueue(
    mut requests: MessageReader<AnnotationCaptureRequest>,
    windows: Query<(Entity, &Window, Has<PrimaryWindow>)>,
    inset: Option<Res<AnnotationViewportInset>>,
    state: Res<AnnotationState>,
    mut sequence: ResMut<CaptureSequence>,
    mut screenshots: MessageWriter<CaptureScreenshotRequest>,
    mut commands: Commands,
) {
    if !vmux_profile::Product::screen() {
        for _ in requests.read() {}
        return;
    }
    let Some((window_entity, window, _)) = windows
        .iter()
        .find(|(_, window, _)| window.focused)
        .or_else(|| windows.iter().find(|(_, _, primary)| *primary))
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
    let viewport_inset = inset.map(|value| *value).unwrap_or_default();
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
        let crop = RegionCrop(&req.region).rect(size, viewport_inset, scale_f32);
        screenshots.write(CaptureScreenshotRequest {
            request_id,
            target: CaptureTarget {
                window: window_entity,
                size,
                scale,
                crop: Some(crop),
            },
            output_dir: output_dir.clone(),
        });
        commands.spawn(PendingCapture {
            request_id,
            annotation_id: req.annotation_id.clone(),
        });
    }
}

fn apply(
    mut responses: MessageReader<CaptureScreenshotResponse>,
    pending: Query<(Entity, &PendingCapture)>,
    mut records: Query<&mut AnnotationRecord>,
    mut state: ResMut<AnnotationState>,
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
        commands.entity(pending_entity).despawn();
        let Ok(captured) = &response.result else {
            continue;
        };
        let path_str = PathBuf::from(&captured.path).to_string_lossy().into_owned();
        for mut record in &mut records {
            if record.item.id != annotation_id {
                continue;
            }
            match &mut record.item.anchor {
                AnnotationAnchor::VisualRegion { region, .. }
                | AnnotationAnchor::ImageRegion { region, .. }
                | AnnotationAnchor::BrowserElement { region, .. } => {
                    region.crop_path = Some(path_str.clone());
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
    use bevy::prelude::MinimalPlugins;
    use bevy_cef::prelude::UiInput;
    use vmux_api::annotation::AnnotationCreateRequest;
    use vmux_capture::screenshots::CapturedScreenshot;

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
        let pin_crop = RegionCrop(&pin).rect(image, AnnotationViewportInset::default(), 1.0);
        assert_eq!(pin_crop.w, 240);
        assert_eq!(pin_crop.h, 144);

        let inset = AnnotationViewportInset {
            left_px: 200.0,
            top_px: 50.0,
            right_px: 0.0,
            bottom_px: 0.0,
        };
        let inset_crop = RegionCrop(&pin).rect(image, inset, 1.0);
        assert!(inset_crop.x >= 200);
        assert!(inset_crop.y >= 50);

        let edge_box = VisualRegion {
            x_bp: 9000,
            y_bp: 9000,
            width_bp: 2000,
            height_bp: 2000,
            crop_path: None,
            context_path: None,
        };
        let box_crop = RegionCrop(&edge_box).rect(image, AnnotationViewportInset::default(), 1.0);
        assert!(box_crop.x + box_crop.w <= image.width);
        assert!(box_crop.y + box_crop.h <= image.height);
    }

    #[test]
    fn screenshot_response_attaches_crop_path_to_matching_annotation() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, crate::AnnotationPlugin));
        app.world_mut().resource_mut::<AnnotationState>().store_root =
            Some(dir.path().to_path_buf());
        app.world_mut()
            .insert_resource(ActiveAnnotationSpace("cap-space".to_string()));
        app.world_mut().spawn((Window::default(), PrimaryWindow));
        app.update();

        app.world_mut().trigger(UiInput {
            webview: Entity::PLACEHOLDER,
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

        let pending_id = {
            let mut q = app.world_mut().query::<&PendingCapture>();
            q.single(app.world()).unwrap().request_id
        };
        app.world_mut().write_message(CaptureScreenshotResponse {
            request_id: pending_id,
            result: Ok(CapturedScreenshot {
                path: dir.path().join("crops/shot-1.png"),
                png: vec![137, 80, 78, 71],
                width: 240,
                height: 160,
            }),
        });
        app.update();

        let mut records = app.world_mut().query::<&AnnotationRecord>();
        let rec = records.single(app.world()).unwrap();
        match &rec.item.anchor {
            AnnotationAnchor::VisualRegion { region, .. } => {
                assert!(
                    region
                        .crop_path
                        .as_deref()
                        .is_some_and(|p| p.ends_with("shot-1.png"))
                );
            }
            other => panic!("unexpected anchor: {other:?}"),
        }
    }
}
