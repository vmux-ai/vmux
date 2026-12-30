use std::time::SystemTime;

use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::prelude::{
    Commands, Entity, IntoScheduleConfigs, Message, MessageWriter, On, PopulatedMessageReader,
    Query, Single,
};
use vmux_api::annotation::{
    AnnotationAnchor, AnnotationClearResolvedRequest, AnnotationCreateRequest,
    AnnotationDeleteRequest, AnnotationDraft, AnnotationDraftBodyRequest,
    AnnotationDraftCancelRequest, AnnotationDraftCommitRequest, AnnotationDraftOpenRequest,
    AnnotationDragEndRequest, AnnotationDragOrigin, AnnotationDragPreview,
    AnnotationDragStartRequest, AnnotationHoverClearRequest, AnnotationHoverTarget, AnnotationItem,
    AnnotationModeToggleRequest, AnnotationPointerMoveRequest, AnnotationQuickNoteBodyRequest,
    AnnotationStatus, AnnotationStatusRequest, AnnotationTool, AnnotationTrayToggleRequest,
    AnnotationUpdateRequest, VisualRegion,
};
use vmux_ecs::{DomainSet, PipelinePlugin, UiEvent};
use vmux_manifest::command::CommandMessagePlugin;

use super::enrich::{
    CachedDomNode, HOVER_CACHE_TTL_SECS, HoverHitQuery, HoverSnapshotCache, HoverSnapshotRequest,
    NormalizedUrl,
};
use super::store::{AnnotationCreated, AnnotationRecord, AnnotationState, WallTimestamp};

const DRAG_MIN_BP: u16 = 120;

pub(super) struct IntakePlugin;

impl Plugin for IntakePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            PipelinePlugin,
            CommandMessagePlugin {
                registrations: &[AnnotateToggleRequest::COMMAND_MESSAGE],
            },
        ))
        .add_message::<AnnotateToggleRequest>()
        .add_observer(on_mode_toggle)
        .add_observer(on_tray_toggle)
        .add_observer(on_drag_start)
        .add_observer(on_pointer_move)
        .add_observer(on_hover_clear)
        .add_observer(on_drag_end)
        .add_observer(on_draft_open)
        .add_observer(on_draft_body)
        .add_observer(on_draft_commit)
        .add_observer(on_draft_cancel)
        .add_observer(on_quick_note_body)
        .add_observer(on_create)
        .add_observer(on_update)
        .add_observer(on_status)
        .add_observer(on_delete)
        .add_observer(on_clear_resolved)
        .add_systems(Update, toggle_mode.in_set(DomainSet::Domain));
    }
}

#[vmux_manifest::command::command("annotate_toggle")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
struct AnnotateToggleRequest;

fn toggle_mode(
    mut requests: PopulatedMessageReader<AnnotateToggleRequest>,
    mut state: Single<&mut AnnotationState>,
    mut cache: Single<&mut HoverSnapshotCache>,
    mut hover_requests: MessageWriter<HoverSnapshotRequest>,
) {
    for _ in requests.read() {
        state.mode_active = !state.mode_active;
        if !state.mode_active {
            state.drag_origin = None;
            state.drag_preview = None;
            state.hover_target = None;
            state.draft = None;
            cache.last_pointer = None;
        } else {
            hover_requests.write(HoverSnapshotRequest);
        }
        state.dirty_ui = true;
    }
}

fn on_mode_toggle(
    trigger: On<UiEvent<AnnotationModeToggleRequest>>,
    mut state: Single<&mut AnnotationState>,
    mut cache: Single<&mut HoverSnapshotCache>,
    mut hover_requests: MessageWriter<HoverSnapshotRequest>,
) {
    let req = &trigger.event().payload;
    if let Some(tool) = req.tool {
        state.tool = tool;
    }
    let next = req.active.unwrap_or(!state.mode_active);
    state.mode_active = next;
    if !next {
        state.drag_origin = None;
        state.drag_preview = None;
        state.hover_target = None;
        state.draft = None;
        cache.last_pointer = None;
    } else {
        state.tray_open = false;
        hover_requests.write(HoverSnapshotRequest);
    }
    state.dirty_ui = true;
}

fn on_tray_toggle(
    trigger: On<UiEvent<AnnotationTrayToggleRequest>>,
    mut state: Single<&mut AnnotationState>,
) {
    let next = trigger.event().payload.open.unwrap_or(!state.tray_open);
    state.tray_open = next;
    state.dirty_ui = true;
}

fn on_drag_start(
    trigger: On<UiEvent<AnnotationDragStartRequest>>,
    mut state: Single<&mut AnnotationState>,
) {
    if !state.mode_active {
        return;
    }
    let req = trigger.event().payload;
    state.drag_origin = Some(AnnotationDragOrigin {
        x_bp: req.x_bp.min(10_000),
        y_bp: req.y_bp.min(10_000),
    });
    state.drag_preview = None;
    state.dirty_ui = true;
}

fn on_pointer_move(
    trigger: On<UiEvent<AnnotationPointerMoveRequest>>,
    mut cache: Single<&mut HoverSnapshotCache>,
    cached_nodes: Query<&CachedDomNode>,
    mut hover_requests: MessageWriter<HoverSnapshotRequest>,
    mut state: Single<&mut AnnotationState>,
) {
    if !state.mode_active || state.draft.is_some() {
        return;
    }
    let req = &trigger.event().payload;
    let x = req.x_bp.min(10_000);
    let y = req.y_bp.min(10_000);
    if let Some(origin) = state.drag_origin.as_ref() {
        let next_preview = if state.tool == AnnotationTool::Pin {
            None
        } else {
            let sx = origin.x_bp.min(10_000);
            let sy = origin.y_bp.min(10_000);
            let dx = sx.abs_diff(x);
            let dy = sy.abs_diff(y);
            if dx >= DRAG_MIN_BP || dy >= DRAG_MIN_BP {
                Some(AnnotationDragPreview {
                    x_bp: sx.min(x),
                    y_bp: sy.min(y),
                    width_bp: dx,
                    height_bp: dy,
                })
            } else {
                None
            }
        };
        if state.drag_preview != next_preview || state.hover_target.is_some() {
            state.drag_preview = next_preview;
            state.hover_target = None;
            state.dirty_ui = true;
        }
        return;
    }
    let is_web = req.url.starts_with("http://") || req.url.starts_with("https://");
    if state.tool != AnnotationTool::Auto || !is_web {
        cache.last_pointer = None;
        if state.hover_target.take().is_some() {
            state.dirty_ui = true;
        }
        return;
    }
    cache.last_pointer = Some((req.url.clone(), x, y));
    let now = u64::from(WallTimestamp(SystemTime::now()));
    let cached_norm = String::from(NormalizedUrl(&cache.url));
    let req_norm = String::from(NormalizedUrl(&req.url));
    if !cache.inflight
        && (cached_norm.is_empty()
            || cached_norm != req_norm
            || now.saturating_sub(cache.fetched_at_secs) >= HOVER_CACHE_TTL_SECS)
    {
        hover_requests.write(HoverSnapshotRequest);
    }
    let next_hover = Option::<AnnotationHoverTarget>::from(HoverHitQuery {
        cached_url: &cache.url,
        url: &req.url,
        x_bp: x,
        y_bp: y,
        nodes: cached_nodes.iter(),
    });
    if state.hover_target != next_hover {
        state.hover_target = next_hover;
        state.dirty_ui = true;
    }
}

fn on_hover_clear(
    _trigger: On<UiEvent<AnnotationHoverClearRequest>>,
    mut cache: Single<&mut HoverSnapshotCache>,
    mut state: Single<&mut AnnotationState>,
) {
    cache.last_pointer = None;
    if state.hover_target.take().is_some() {
        state.dirty_ui = true;
    }
}

fn on_drag_end(
    trigger: On<UiEvent<AnnotationDragEndRequest>>,
    mut state: Single<&mut AnnotationState>,
) {
    if !state.mode_active {
        return;
    }
    let req = &trigger.event().payload;
    state.drag_preview = None;
    let origin = state.drag_origin.take().unwrap_or(AnnotationDragOrigin {
        x_bp: req.x_bp.min(10_000),
        y_bp: req.y_bp.min(10_000),
    });
    let sx = origin.x_bp.min(10_000);
    let sy = origin.y_bp.min(10_000);
    let ex = req.x_bp.min(10_000);
    let ey = req.y_bp.min(10_000);
    let dx = sx.abs_diff(ex);
    let dy = sy.abs_diff(ey);
    let is_pin = state.tool == AnnotationTool::Pin || (dx < DRAG_MIN_BP && dy < DRAG_MIN_BP);
    let snapped_hover = if is_pin && state.tool == AnnotationTool::Auto {
        let req_norm = String::from(NormalizedUrl(&req.url));
        state.hover_target.take().filter(|hover| {
            let hover_norm = String::from(NormalizedUrl(&hover.url));
            !hover_norm.is_empty() && hover_norm == req_norm
        })
    } else {
        state.hover_target = None;
        None
    };
    let anchor = if let Some(hover) = snapped_hover {
        let dom_path = if hover.accessible_name.is_empty() {
            hover.role.clone()
        } else {
            format!("{} \"{}\"", hover.role, hover.accessible_name)
        };
        AnnotationAnchor::BrowserElement {
            url: req.url.clone(),
            title: req.title.clone(),
            css_selector: hover.css_selector,
            dom_path,
            role: hover.role,
            accessible_name: hover.accessible_name,
            text_excerpt: hover.text_excerpt,
            region: VisualRegion {
                x_bp: hover.x_bp,
                y_bp: hover.y_bp,
                width_bp: hover.width_bp,
                height_bp: hover.height_bp,
                crop_path: None,
                context_path: None,
            },
        }
    } else {
        let region = if is_pin {
            VisualRegion {
                x_bp: ex,
                y_bp: ey,
                width_bp: 0,
                height_bp: 0,
                crop_path: None,
                context_path: None,
            }
        } else {
            VisualRegion {
                x_bp: sx.min(ex),
                y_bp: sy.min(ey),
                width_bp: dx,
                height_bp: dy,
                crop_path: None,
                context_path: None,
            }
        };
        AnnotationAnchor::VisualRegion {
            url: req.url.clone(),
            title: req.title.clone(),
            page_kind: req.page_kind.clone(),
            region,
        }
    };
    state.draft = Some(AnnotationDraft {
        anchor,
        body: String::new(),
    });
    state.dirty_ui = true;
}

fn on_draft_open(
    trigger: On<UiEvent<AnnotationDraftOpenRequest>>,
    mut state: Single<&mut AnnotationState>,
) {
    let anchor = trigger.event().payload.anchor.clone();
    state.mode_active = false;
    state.drag_origin = None;
    state.drag_preview = None;
    state.hover_target = None;
    if !matches!(anchor, AnnotationAnchor::DiffLine { .. }) {
        state.tray_open = true;
    }
    state.draft = Some(AnnotationDraft {
        anchor,
        body: String::new(),
    });
    state.dirty_ui = true;
}

fn on_draft_body(
    trigger: On<UiEvent<AnnotationDraftBodyRequest>>,
    mut state: Single<&mut AnnotationState>,
) {
    if let Some(draft) = state.draft.as_mut() {
        draft.body = trigger.event().payload.body.clone();
        state.dirty_ui = true;
    }
}

fn on_draft_commit(
    _trigger: On<UiEvent<AnnotationDraftCommitRequest>>,
    mut state: Single<&mut AnnotationState>,
    mut commands: Commands,
) {
    let Some(draft) = state.draft.take() else {
        return;
    };
    let trimmed = draft.body.trim().to_string();
    if trimmed.is_empty() {
        state.draft = Some(draft);
        return;
    }
    let number = state.next_number.max(1);
    state.next_number = number.saturating_add(1);
    let now = u64::from(WallTimestamp(SystemTime::now()));
    let item = AnnotationItem {
        id: format!("ann-{}-{number}", state.active_space_id),
        number,
        space_id: state.active_space_id.clone(),
        anchor: draft.anchor,
        body: trimmed,
        status: AnnotationStatus::Open,
        created_at_secs: now,
        updated_at_secs: now,
    };
    commands.spawn(AnnotationRecord { item: item.clone() });
    commands.trigger(AnnotationCreated(item));
    state.dirty_store = true;
    state.dirty_ui = true;
    state.last_error = None;
}

fn on_draft_cancel(
    _trigger: On<UiEvent<AnnotationDraftCancelRequest>>,
    mut state: Single<&mut AnnotationState>,
) {
    state.drag_origin = None;
    state.drag_preview = None;
    state.hover_target = None;
    state.draft = None;
    state.dirty_ui = true;
}

fn on_quick_note_body(
    trigger: On<UiEvent<AnnotationQuickNoteBodyRequest>>,
    mut state: Single<&mut AnnotationState>,
) {
    state.quick_note_draft = trigger.event().payload.body.clone();
    state.dirty_ui = true;
}

fn on_create(
    trigger: On<UiEvent<AnnotationCreateRequest>>,
    mut state: Single<&mut AnnotationState>,
    mut commands: Commands,
) {
    let req = &trigger.event().payload;
    let trimmed = req.body.trim().to_string();
    if trimmed.is_empty() {
        return;
    }
    let number = state.next_number.max(1);
    state.next_number = number.saturating_add(1);
    let now = u64::from(WallTimestamp(SystemTime::now()));
    let item = AnnotationItem {
        id: format!("ann-{}-{number}", state.active_space_id),
        number,
        space_id: state.active_space_id.clone(),
        anchor: req.anchor.clone(),
        body: trimmed,
        status: AnnotationStatus::Open,
        created_at_secs: now,
        updated_at_secs: now,
    };
    commands.spawn(AnnotationRecord { item: item.clone() });
    commands.trigger(AnnotationCreated(item));
    state.dirty_store = true;
    state.dirty_ui = true;
    state.last_error = None;
    state.quick_note_draft.clear();
}

fn on_update(
    trigger: On<UiEvent<AnnotationUpdateRequest>>,
    mut records: Query<&mut AnnotationRecord>,
    mut state: Single<&mut AnnotationState>,
) {
    let req = &trigger.event().payload;
    let trimmed = req.body.trim().to_string();
    if trimmed.is_empty() {
        return;
    }
    for mut record in &mut records {
        if record.item.id == req.id {
            record.item.body = trimmed;
            record.item.updated_at_secs = u64::from(WallTimestamp(SystemTime::now()));
            state.dirty_store = true;
            state.dirty_ui = true;
            break;
        }
    }
}

fn on_status(
    trigger: On<UiEvent<AnnotationStatusRequest>>,
    mut records: Query<&mut AnnotationRecord>,
    mut state: Single<&mut AnnotationState>,
) {
    let req = &trigger.event().payload;
    for mut record in &mut records {
        if record.item.id == req.id {
            record.item.status = req.status;
            record.item.updated_at_secs = u64::from(WallTimestamp(SystemTime::now()));
            state.dirty_store = true;
            state.dirty_ui = true;
            break;
        }
    }
}

fn on_delete(
    trigger: On<UiEvent<AnnotationDeleteRequest>>,
    records: Query<(Entity, &AnnotationRecord)>,
    mut state: Single<&mut AnnotationState>,
    mut commands: Commands,
) {
    let target = &trigger.event().payload.id;
    for (entity, record) in &records {
        if record.item.id == *target {
            commands.entity(entity).despawn();
            state.dirty_store = true;
            state.dirty_ui = true;
            break;
        }
    }
}

fn on_clear_resolved(
    _trigger: On<UiEvent<AnnotationClearResolvedRequest>>,
    records: Query<(Entity, &AnnotationRecord)>,
    mut state: Single<&mut AnnotationState>,
    mut commands: Commands,
) {
    let mut removed = false;
    for (entity, record) in &records {
        if record.item.space_id == state.active_space_id
            && record.item.status == AnnotationStatus::Resolved
        {
            commands.entity(entity).despawn();
            removed = true;
        }
    }
    if removed {
        state.dirty_store = true;
        state.dirty_ui = true;
    }
}
