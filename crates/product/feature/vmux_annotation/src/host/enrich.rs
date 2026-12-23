use std::time::SystemTime;

use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::prelude::{
    Commands, Component, Entity, IntoScheduleConfigs, Message, MessageReader, MessageWriter, Query,
    ResMut, Resource, Single,
};
use bevy_ecs::schedule::SystemCondition;
use bevy_ecs::schedule::common_conditions::{any_with_component, on_message};
use serde_json::Value;
use vmux_api::annotation::{AnnotationAnchor, AnnotationHoverTarget};
use vmux_ecs::browser::{BrowserSnapshotRequest, BrowserSnapshotResponse};

use super::AnnotationSet;
use super::store::{AnnotationRecord, AnnotationState, WallTimestamp};

pub(super) const HOVER_CACHE_TTL_SECS: u64 = 2;

pub(super) struct EnrichPlugin;

impl Plugin for EnrichPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<AnnotationDomEnrichRequest>()
            .add_message::<AnnotationHoverSnapshotRequest>()
            .add_message::<BrowserSnapshotRequest>()
            .add_message::<BrowserSnapshotResponse>()
            .init_resource::<EnrichSequence>()
            .add_systems(
                Update,
                (
                    request.run_if(on_message::<AnnotationDomEnrichRequest>),
                    request_hover.run_if(on_message::<AnnotationHoverSnapshotRequest>),
                    apply.run_if(on_message::<BrowserSnapshotResponse>).run_if(
                        any_with_component::<PendingDomEnrich>
                            .or_else(any_with_component::<PendingHoverSnapshot>),
                    ),
                )
                    .chain()
                    .in_set(AnnotationSet::Sync),
            );
    }
}

#[derive(Message, Clone, Debug)]
pub(super) struct AnnotationDomEnrichRequest {
    pub(super) annotation_id: String,
    pub(super) x_bp: u16,
    pub(super) y_bp: u16,
}

#[derive(Message, Clone, Debug, Default)]
pub(super) struct AnnotationHoverSnapshotRequest;

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub(super) struct CachedDomNode {
    pub(super) ref_id: u32,
    pub(super) role: String,
    pub(super) accessible_name: String,
    pub(super) text_excerpt: String,
    pub(super) x_bp: u16,
    pub(super) y_bp: u16,
    pub(super) width_bp: u16,
    pub(super) height_bp: u16,
}

#[derive(Component, Clone, Debug, Default)]
pub(super) struct HoverSnapshotCache {
    pub(super) url: String,
    pub(super) fetched_at_secs: u64,
    pub(super) inflight: bool,
    pub(super) last_pointer: Option<(String, u16, u16)>,
}

pub(super) struct NormalizedUrl<'a>(pub(super) &'a str);

impl NormalizedUrl<'_> {
    pub(super) fn canonical(self) -> String {
        let trimmed = self.0.trim();
        let without_fragment = trimmed.split('#').next().unwrap_or(trimmed);
        without_fragment.trim_end_matches('/').to_string()
    }

    pub(super) fn matches(self, other: &str) -> bool {
        let left = self.canonical();
        let right = NormalizedUrl(other).canonical();
        !left.is_empty() && left == right
    }
}

#[derive(Component, Clone, Debug)]
struct PendingDomEnrich {
    request_id: [u8; 16],
    annotation_id: String,
    x_bp: u16,
    y_bp: u16,
}

#[derive(Component, Clone, Debug)]
struct PendingHoverSnapshot {
    request_id: [u8; 16],
}

#[derive(Resource, Default)]
struct EnrichSequence(u64);

pub(super) struct HoverHitQuery<'a> {
    pub(super) cached_url: &'a str,
    pub(super) url: &'a str,
    pub(super) x_bp: u16,
    pub(super) y_bp: u16,
}

impl HoverHitQuery<'_> {
    pub(super) fn pick<'a>(
        self,
        nodes: impl IntoIterator<Item = &'a CachedDomNode>,
    ) -> Option<AnnotationHoverTarget> {
        if !NormalizedUrl(self.cached_url).matches(self.url) {
            return None;
        }
        let mut best: Option<(u32, &CachedDomNode)> = None;
        for node in nodes {
            let x1 = node.x_bp.saturating_add(node.width_bp);
            let y1 = node.y_bp.saturating_add(node.height_bp);
            if node.width_bp == 0
                || node.height_bp == 0
                || self.x_bp < node.x_bp
                || self.x_bp > x1
                || self.y_bp < node.y_bp
                || self.y_bp > y1
            {
                continue;
            }
            let area = u32::from(node.width_bp).saturating_mul(u32::from(node.height_bp));
            if best.is_some_and(|(best_area, _)| area >= best_area) {
                continue;
            }
            best = Some((area, node));
        }
        let (_, node) = best?;
        Some(AnnotationHoverTarget {
            url: self.url.to_string(),
            ref_id: node.ref_id,
            css_selector: format!("[data-vmux-ref='{}']", node.ref_id),
            role: node.role.clone(),
            accessible_name: node.accessible_name.clone(),
            text_excerpt: node.text_excerpt.clone(),
            x_bp: node.x_bp,
            y_bp: node.y_bp,
            width_bp: node.width_bp,
            height_bp: node.height_bp,
        })
    }
}

struct SnapshotNodes<'a>(&'a Value);

impl SnapshotNodes<'_> {
    fn parse(&self) -> Option<(String, Vec<CachedDomNode>)> {
        let url = self.0.get("url").and_then(Value::as_str)?.to_string();
        let viewport = self.0.get("viewport")?;
        let vw = viewport.get("width")?.as_f64()?;
        let vh = viewport.get("height")?.as_f64()?;
        if vw <= 0.0 || vh <= 0.0 {
            return None;
        }
        let raw_nodes = self.0.get("nodes")?.as_array()?;
        let mut out = Vec::with_capacity(raw_nodes.len());
        for node in raw_nodes {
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
            if w <= 0.0 || h <= 0.0 {
                continue;
            }
            let ref_id = node.get("ref").and_then(Value::as_u64).unwrap_or(0) as u32;
            let role = node
                .get("role")
                .and_then(Value::as_str)
                .unwrap_or("element")
                .to_string();
            let accessible_name = node
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let text_excerpt = node
                .get("value")
                .and_then(Value::as_str)
                .filter(|v| !v.is_empty())
                .unwrap_or(&accessible_name)
                .chars()
                .take(160)
                .collect();
            let x_bp = ((x / vw).clamp(0.0, 1.0) * 10_000.0).round() as u16;
            let y_bp = ((y / vh).clamp(0.0, 1.0) * 10_000.0).round() as u16;
            let width_bp = ((w / vw).clamp(0.0, 1.0) * 10_000.0).round() as u16;
            let height_bp = ((h / vh).clamp(0.0, 1.0) * 10_000.0).round() as u16;
            out.push(CachedDomNode {
                ref_id,
                role,
                accessible_name,
                text_excerpt,
                x_bp,
                y_bp,
                width_bp,
                height_bp,
            });
        }
        Some((url, out))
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

fn request_hover(
    mut requests: MessageReader<AnnotationHoverSnapshotRequest>,
    mut sequence: ResMut<EnrichSequence>,
    mut cache: Single<&mut HoverSnapshotCache>,
    mut snapshots: MessageWriter<BrowserSnapshotRequest>,
    mut commands: Commands,
) {
    let mut requested = false;
    for _ in requests.read() {
        requested = true;
    }
    if !requested || cache.inflight {
        return;
    }
    cache.inflight = true;
    sequence.0 = sequence.0.wrapping_add(1);
    let mut request_id = [0u8; 16];
    request_id[..8].copy_from_slice(b"vmux-hov");
    request_id[8..].copy_from_slice(&sequence.0.to_be_bytes());
    snapshots.write(BrowserSnapshotRequest {
        request_id,
        pane: None,
        webview: None,
    });
    commands.spawn(PendingHoverSnapshot { request_id });
}

#[allow(clippy::too_many_arguments)]
fn apply(
    mut responses: MessageReader<BrowserSnapshotResponse>,
    pending_enrich: Query<(Entity, &PendingDomEnrich)>,
    pending_hover: Query<(Entity, &PendingHoverSnapshot)>,
    existing_nodes: Query<Entity, bevy_ecs::prelude::With<CachedDomNode>>,
    mut records: Query<&mut AnnotationRecord>,
    mut cache: Single<&mut HoverSnapshotCache>,
    mut state: Single<&mut AnnotationState>,
    mut commands: Commands,
) {
    let now = WallTimestamp(SystemTime::now()).secs();
    for response in responses.read() {
        let rid = response.request_id;
        let enrich = if let Some((e, _)) = pending_hover.iter().find(|(_, i)| i.request_id == rid) {
            commands.entity(e).despawn();
            cache.inflight = false;
            None
        } else if let Some((e, i)) = pending_enrich.iter().find(|(_, i)| i.request_id == rid) {
            commands.entity(e).despawn();
            Some((i.annotation_id.clone(), i.x_bp, i.y_bp))
        } else {
            continue;
        };
        let Some((snapshot_url, nodes)) = response
            .result
            .as_ref()
            .ok()
            .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
            .and_then(|parsed| SnapshotNodes(&parsed).parse())
        else {
            continue;
        };
        for old in &existing_nodes {
            commands.entity(old).despawn();
        }
        cache.url.clone_from(&snapshot_url);
        cache.fetched_at_secs = now;
        let active = state.mode_active && state.draft.is_none() && state.drag_origin.is_none();
        let target = match &enrich {
            None if active => cache
                .last_pointer
                .as_ref()
                .map(|(u, x, y)| (u.as_str(), *x, *y)),
            Some((_, x, y)) => Some((snapshot_url.as_str(), *x, *y)),
            None => None,
        };
        let hit = target.and_then(|(url, x_bp, y_bp)| {
            HoverHitQuery {
                cached_url: &cache.url,
                url,
                x_bp,
                y_bp,
            }
            .pick(&nodes)
        });
        if let Some((id, ..)) = enrich {
            if let Some(hit) = hit
                && let Some(mut record) = records.iter_mut().find(|r| r.item.id == id)
                && let AnnotationAnchor::VisualRegion {
                    url, title, region, ..
                } = record.item.anchor.clone()
                && NormalizedUrl(&snapshot_url).matches(&url)
            {
                let dom_path = if hit.accessible_name.is_empty() {
                    hit.role.clone()
                } else {
                    format!("{} \"{}\"", hit.role, hit.accessible_name)
                };
                record.item.anchor = AnnotationAnchor::BrowserElement {
                    url,
                    title,
                    css_selector: hit.css_selector,
                    dom_path,
                    role: hit.role,
                    accessible_name: hit.accessible_name,
                    text_excerpt: hit.text_excerpt,
                    region,
                };
                state.dirty_store = true;
                state.dirty_ui = true;
            }
        } else if target.is_some() && state.hover_target != hit {
            state.hover_target = hit;
            state.dirty_ui = true;
        }
        for node in nodes {
            commands.spawn(node);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ActiveAnnotationSpace;
    use vmux_api::annotation::{
        AnnotationCreateRequest, AnnotationModeToggleRequest, AnnotationPointerMoveRequest,
        AnnotationTool, VisualRegion,
    };
    use vmux_ecs::UiEvent;

    #[test]
    fn browser_snapshot_hit_test_upgrades_visual_region_to_innermost_element() {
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
            .insert_resource(ActiveAnnotationSpace("dom-space".to_string()));
        app.update();

        app.world_mut().trigger(UiEvent {
            page: Entity::PLACEHOLDER,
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
    fn hover_snapshot_cache_snaps_pointer_move_to_innermost_element() {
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
            .insert_resource(ActiveAnnotationSpace("hover-space".to_string()));
        app.update();

        app.world_mut().trigger(UiEvent {
            page: Entity::PLACEHOLDER,
            payload: AnnotationModeToggleRequest {
                active: Some(true),
                tool: Some(AnnotationTool::Auto),
            },
        });
        app.update();

        let hover_req_id = {
            let mut q = app.world_mut().query::<&PendingHoverSnapshot>();
            q.single(app.world()).unwrap().request_id
        };
        let snapshot_json = serde_json::json!({
            "url": "http://127.0.0.1:4173/dashboard",
            "viewport": { "width": 1000, "height": 800 },
            "nodes": [
                { "ref": 1, "role": "region", "name": "Panel", "bbox": [50, 50, 900, 700], "inViewport": true },
                { "ref": 9, "role": "button", "name": "Submit Review", "bbox": [400, 320, 200, 80], "inViewport": true }
            ]
        })
        .to_string();
        app.world_mut().write_message(BrowserSnapshotResponse {
            request_id: hover_req_id,
            result: Ok(snapshot_json),
        });
        app.update();

        app.world_mut().trigger(UiEvent {
            page: Entity::PLACEHOLDER,
            payload: AnnotationPointerMoveRequest {
                x_bp: 5000,
                y_bp: 4500,
                url: "http://127.0.0.1:4173/dashboard".into(),
                page_kind: "browser".into(),
            },
        });
        app.update();

        let hover = app
            .world_mut()
            .query::<&AnnotationState>()
            .single(app.world())
            .unwrap()
            .hover_target
            .clone()
            .expect("hover target should snap to innermost button");
        assert_eq!(hover.ref_id, 9);
        assert_eq!(hover.role, "button");
        assert_eq!(hover.accessible_name, "Submit Review");
        assert_eq!(hover.x_bp, 4000);
        assert_eq!(hover.y_bp, 4000);
        assert_eq!(hover.width_bp, 2000);
        assert_eq!(hover.height_bp, 1000);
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
        let (url, nodes) = SnapshotNodes(&snapshot).parse().unwrap();
        let cache = HoverSnapshotCache {
            url: url.clone(),
            fetched_at_secs: 1,
            inflight: false,
            last_pointer: None,
        };
        assert!(
            HoverHitQuery {
                cached_url: &cache.url,
                url: &url,
                x_bp: 5000,
                y_bp: 5000,
            }
            .pick(&nodes)
            .is_none()
        );
    }

    #[test]
    fn hover_snapshot_matches_trailing_slash_and_highlights_pointer_on_arrival() {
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
            .insert_resource(ActiveAnnotationSpace("instant-hover".to_string()));
        app.update();

        app.world_mut().trigger(UiEvent {
            page: Entity::PLACEHOLDER,
            payload: AnnotationModeToggleRequest {
                active: Some(true),
                tool: Some(AnnotationTool::Auto),
            },
        });
        app.update();

        app.world_mut().trigger(UiEvent {
            page: Entity::PLACEHOLDER,
            payload: AnnotationPointerMoveRequest {
                x_bp: 5000,
                y_bp: 4500,
                url: "https://example.com".into(),
                page_kind: "browser".into(),
            },
        });
        app.update();
        assert!(
            app.world_mut()
                .query::<&AnnotationState>()
                .single(app.world())
                .unwrap()
                .hover_target
                .is_none()
        );

        let hover_req_id = {
            let mut q = app.world_mut().query::<&PendingHoverSnapshot>();
            q.single(app.world()).unwrap().request_id
        };
        let snapshot_json = serde_json::json!({
            "url": "https://example.com/",
            "viewport": { "width": 1000, "height": 800 },
            "nodes": [
                { "ref": 4, "role": "button", "name": "Search", "bbox": [400, 320, 200, 80], "inViewport": true }
            ]
        })
        .to_string();
        app.world_mut().write_message(BrowserSnapshotResponse {
            request_id: hover_req_id,
            result: Ok(snapshot_json),
        });
        app.update();

        let hover = app
            .world_mut()
            .query::<&AnnotationState>()
            .single(app.world())
            .unwrap()
            .hover_target
            .clone()
            .expect("snapshot arrival should immediately highlight cached pointer");
        assert_eq!(hover.ref_id, 4);
        assert_eq!(hover.accessible_name, "Search");
    }
}
