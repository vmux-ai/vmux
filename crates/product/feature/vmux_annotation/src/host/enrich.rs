use bevy::prelude::{
    App, Commands, Component, Entity, IntoScheduleConfigs, Message, MessageReader, MessageWriter,
    Plugin, Query, ResMut, Resource, Update,
};
use serde_json::Value;
use vmux_api::annotation::AnnotationAnchor;
use vmux_ecs::browser::{BrowserSnapshotRequest, BrowserSnapshotResponse};

use super::AnnotationSet;
use super::store::{AnnotationRecord, AnnotationState};

pub(super) struct EnrichPlugin;

impl Plugin for EnrichPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<AnnotationDomEnrichRequest>()
            .add_message::<BrowserSnapshotRequest>()
            .add_message::<BrowserSnapshotResponse>()
            .init_resource::<EnrichSequence>()
            .add_systems(Update, (request, apply).chain().in_set(AnnotationSet::Sync));
    }
}

#[derive(Message, Clone, Debug)]
pub(super) struct AnnotationDomEnrichRequest {
    pub(super) annotation_id: String,
    pub(super) x_bp: u16,
    pub(super) y_bp: u16,
}

#[derive(Component, Clone, Debug)]
struct PendingDomEnrich {
    request_id: [u8; 16],
    annotation_id: String,
    x_bp: u16,
    y_bp: u16,
}

#[derive(Resource, Default)]
struct EnrichSequence(u64);

struct SnapshotHitTest<'a>(&'a Value);

impl SnapshotHitTest<'_> {
    fn pick(&self, x_bp: u16, y_bp: u16) -> Option<(u32, String, String, String)> {
        let viewport = self.0.get("viewport")?;
        let vw = viewport.get("width")?.as_f64()?;
        let vh = viewport.get("height")?.as_f64()?;
        if vw <= 0.0 || vh <= 0.0 {
            return None;
        }
        let px = (f64::from(x_bp.min(10_000)) / 10_000.0) * vw;
        let py = (f64::from(y_bp.min(10_000)) / 10_000.0) * vh;
        let nodes = self.0.get("nodes")?.as_array()?;
        let mut best: Option<(f64, u32, String, String, String)> = None;
        for node in nodes {
            if node.get("inViewport").and_then(Value::as_bool) != Some(true) {
                continue;
            }
            let Some(bbox) = node.get("bbox").and_then(Value::as_array) else {
                continue;
            };
            if bbox.len() != 4 {
                continue;
            }
            let (Some(x), Some(y), Some(w), Some(h)) = (
                bbox[0].as_f64(),
                bbox[1].as_f64(),
                bbox[2].as_f64(),
                bbox[3].as_f64(),
            ) else {
                continue;
            };
            if w <= 0.0 || h <= 0.0 || px < x || px > x + w || py < y || py > y + h {
                continue;
            }
            let area = w * h;
            if best.as_ref().is_some_and(|current| area >= current.0) {
                continue;
            }
            let ref_id = node.get("ref").and_then(Value::as_u64).unwrap_or(0) as u32;
            let role = node
                .get("role")
                .and_then(Value::as_str)
                .unwrap_or("element")
                .to_string();
            let name = node
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let excerpt = node
                .get("value")
                .and_then(Value::as_str)
                .filter(|v| !v.is_empty())
                .unwrap_or(&name)
                .chars()
                .take(160)
                .collect();
            best = Some((area, ref_id, role, name, excerpt));
        }
        best.map(|(_, ref_id, role, name, excerpt)| (ref_id, role, name, excerpt))
    }
}

fn request(
    mut requests: MessageReader<AnnotationDomEnrichRequest>,
    mut sequence: ResMut<EnrichSequence>,
    mut snapshots: MessageWriter<BrowserSnapshotRequest>,
    mut commands: Commands,
) {
    for req in requests.read() {
        sequence.0 = sequence.0.wrapping_add(1);
        let mut request_id = [0u8; 16];
        request_id[..8].copy_from_slice(b"vmux-dom");
        request_id[8..].copy_from_slice(&sequence.0.to_be_bytes());
        snapshots.write(BrowserSnapshotRequest {
            request_id,
            pane: None,
            webview: None,
        });
        commands.spawn(PendingDomEnrich {
            request_id,
            annotation_id: req.annotation_id.clone(),
            x_bp: req.x_bp,
            y_bp: req.y_bp,
        });
    }
}

fn apply(
    mut responses: MessageReader<BrowserSnapshotResponse>,
    pending: Query<(Entity, &PendingDomEnrich)>,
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
        let (x_bp, y_bp) = (entry.x_bp, entry.y_bp);
        commands.entity(pending_entity).despawn();
        let Ok(raw_json) = &response.result else {
            continue;
        };
        let Ok(parsed) = serde_json::from_str::<Value>(raw_json) else {
            continue;
        };
        let Some((ref_id, role, accessible_name, text_excerpt)) =
            SnapshotHitTest(&parsed).pick(x_bp, y_bp)
        else {
            continue;
        };
        let snapshot_url = parsed.get("url").and_then(Value::as_str);
        for mut record in &mut records {
            if record.item.id != annotation_id {
                continue;
            }
            if let AnnotationAnchor::VisualRegion {
                url, title, region, ..
            } = record.item.anchor.clone()
                && snapshot_url == Some(url.as_str())
            {
                let css_selector = format!("[data-vmux-ref='{ref_id}']");
                let dom_path = if accessible_name.is_empty() {
                    role.clone()
                } else {
                    format!("{role} \"{accessible_name}\"")
                };
                record.item.anchor = AnnotationAnchor::BrowserElement {
                    url,
                    title,
                    css_selector,
                    dom_path,
                    role,
                    accessible_name,
                    text_excerpt,
                    region,
                };
                state.dirty_store = true;
                state.dirty_ui = true;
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
    use vmux_api::annotation::{AnnotationCreateRequest, VisualRegion};

    #[test]
    fn browser_snapshot_hit_test_upgrades_visual_region_to_innermost_element() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, crate::AnnotationPlugin));
        app.world_mut().resource_mut::<AnnotationState>().store_root =
            Some(dir.path().to_path_buf());
        app.world_mut()
            .insert_resource(ActiveAnnotationSpace("dom-space".to_string()));
        app.update();

        app.world_mut().trigger(UiInput {
            webview: Entity::PLACEHOLDER,
            payload: AnnotationCreateRequest {
                anchor: AnnotationAnchor::VisualRegion {
                    url: "http://127.0.0.1:4173/dashboard".into(),
                    title: "Dashboard".into(),
                    page_kind: "browser".into(),
                    region: VisualRegion {
                        x_bp: 5000,
                        y_bp: 5000,
                        width_bp: 0,
                        height_bp: 0,
                        crop_path: Some("/tmp/crop.png".into()),
                        context_path: None,
                    },
                },
                body: "Increase CTA contrast".into(),
            },
        });
        app.update();

        let pending_id = {
            let mut q = app.world_mut().query::<&PendingDomEnrich>();
            q.single(app.world()).unwrap().request_id
        };
        let snapshot_json = serde_json::json!({
            "url": "http://127.0.0.1:4173/dashboard",
            "title": "Dashboard",
            "viewport": { "width": 1000, "height": 800, "scrollX": 0, "scrollY": 0, "pageWidth": 1000, "pageHeight": 800 },
            "nodes": [
                { "ref": 1, "role": "region", "name": "Hero Card", "bbox": [100, 100, 800, 600], "inViewport": true },
                { "ref": 7, "role": "button", "name": "Deploy now", "bbox": [440, 380, 140, 44], "inViewport": true }
            ]
        })
        .to_string();
        app.world_mut().write_message(BrowserSnapshotResponse {
            request_id: pending_id,
            result: Ok(snapshot_json),
        });
        app.update();

        let mut records = app.world_mut().query::<&AnnotationRecord>();
        let rec = records.single(app.world()).unwrap();
        match &rec.item.anchor {
            AnnotationAnchor::BrowserElement {
                css_selector,
                role,
                accessible_name,
                region,
                ..
            } => {
                assert_eq!(css_selector, "[data-vmux-ref='7']");
                assert_eq!(role, "button");
                assert_eq!(accessible_name, "Deploy now");
                assert_eq!(region.crop_path.as_deref(), Some("/tmp/crop.png"));
            }
            other => panic!("expected BrowserElement upgrade, got {other:?}"),
        }
    }

    #[test]
    fn snapshot_hit_test_ignores_off_viewport_nodes_without_explicit_true_flag() {
        let snapshot = serde_json::json!({
            "url": "http://127.0.0.1:4173/dashboard",
            "viewport": { "width": 1000, "height": 800 },
            "nodes": [
                { "ref": 9, "role": "button", "name": "Offscreen", "bbox": [400, 350, 200, 100] }
            ]
        });
        assert!(SnapshotHitTest(&snapshot).pick(5000, 5000).is_none());
    }
}
