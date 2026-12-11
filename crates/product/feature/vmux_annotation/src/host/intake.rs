use std::time::SystemTime;

use bevy::prelude::{
    App, Commands, Entity, IntoScheduleConfigs, MessageReader, On, Plugin, Query, ResMut, Update,
};
use bevy_cef::prelude::UiInput;
use vmux_api::annotation::{
    AnnotationAnchor, AnnotationClearResolvedRequest, AnnotationCreateRequest,
    AnnotationDeleteRequest, AnnotationDraft, AnnotationDraftBodyRequest,
    AnnotationDraftCancelRequest, AnnotationDraftCommitRequest, AnnotationDraftOpenRequest,
    AnnotationDragEndRequest, AnnotationDragOrigin, AnnotationDragStartRequest,
    AnnotationModeToggleRequest, AnnotationQuickNoteBodyRequest, AnnotationStatus,
    AnnotationStatusRequest, AnnotationTool, AnnotationTrayToggleRequest, AnnotationUpdateRequest,
    VisualRegion,
};
use vmux_command::{CommandInvocation, ReadCommandRequests};

use super::store::{AnnotationRecord, AnnotationRecords, AnnotationState, WallTimestamp};

const DRAG_MIN_BP: u16 = 120;

pub(super) struct IntakePlugin;

impl Plugin for IntakePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<CommandInvocation>()
            .add_observer(on_mode_toggle)
            .add_observer(on_tray_toggle)
            .add_observer(on_drag_start)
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
            .add_systems(Update, read_commands.in_set(ReadCommandRequests));
    }
}

fn read_commands(
    mut invocations: MessageReader<CommandInvocation>,
    mut state: ResMut<AnnotationState>,
) {
    for invocation in invocations.read() {
        if invocation.id == "annotate_toggle" {
            state.mode_active = !state.mode_active;
            if !state.mode_active {
                state.drag_origin = None;
                state.draft = None;
            }
            state.dirty_ui = true;
        }
    }
}

fn on_mode_toggle(
    trigger: On<UiInput<AnnotationModeToggleRequest>>,
    mut state: ResMut<AnnotationState>,
) {
    let req = &trigger.event().payload;
    if let Some(tool) = req.tool {
        state.tool = tool;
    }
    let next = req.active.unwrap_or(!state.mode_active);
    state.mode_active = next;
    if !next {
        state.drag_origin = None;
        state.draft = None;
    } else {
        state.tray_open = false;
    }
    state.dirty_ui = true;
}

fn on_tray_toggle(
    trigger: On<UiInput<AnnotationTrayToggleRequest>>,
    mut state: ResMut<AnnotationState>,
) {
    let next = trigger.event().payload.open.unwrap_or(!state.tray_open);
    state.tray_open = next;
    state.dirty_ui = true;
}

fn on_drag_start(
    trigger: On<UiInput<AnnotationDragStartRequest>>,
    mut state: ResMut<AnnotationState>,
) {
    if !state.mode_active {
        return;
    }
    let req = trigger.event().payload;
    state.drag_origin = Some(AnnotationDragOrigin {
        x_bp: req.x_bp.min(10_000),
        y_bp: req.y_bp.min(10_000),
    });
    state.dirty_ui = true;
}

fn on_drag_end(trigger: On<UiInput<AnnotationDragEndRequest>>, mut state: ResMut<AnnotationState>) {
    if !state.mode_active {
        return;
    }
    let req = &trigger.event().payload;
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
    let anchor = AnnotationAnchor::VisualRegion {
        url: req.url.clone(),
        title: req.title.clone(),
        page_kind: req.page_kind.clone(),
        region,
    };
    state.draft = Some(AnnotationDraft {
        anchor,
        body: String::new(),
    });
    state.dirty_ui = true;
}

fn on_draft_open(
    trigger: On<UiInput<AnnotationDraftOpenRequest>>,
    mut state: ResMut<AnnotationState>,
) {
    state.mode_active = false;
    state.drag_origin = None;
    state.tray_open = true;
    state.draft = Some(AnnotationDraft {
        anchor: trigger.event().payload.anchor.clone(),
        body: String::new(),
    });
    state.dirty_ui = true;
}

fn on_draft_body(
    trigger: On<UiInput<AnnotationDraftBodyRequest>>,
    mut state: ResMut<AnnotationState>,
) {
    if let Some(draft) = state.draft.as_mut() {
        draft.body = trigger.event().payload.body.clone();
        state.dirty_ui = true;
    }
}

fn on_draft_commit(
    _trigger: On<UiInput<AnnotationDraftCommitRequest>>,
    mut records: AnnotationRecords,
) {
    let Some(draft) = records.state.draft.take() else {
        return;
    };
    if records
        .create(draft.anchor.clone(), draft.body.clone())
        .is_none()
    {
        records.state.draft = Some(draft);
        return;
    }
    records.state.dirty_ui = true;
}

fn on_draft_cancel(
    _trigger: On<UiInput<AnnotationDraftCancelRequest>>,
    mut state: ResMut<AnnotationState>,
) {
    state.drag_origin = None;
    state.draft = None;
    state.dirty_ui = true;
}

fn on_quick_note_body(
    trigger: On<UiInput<AnnotationQuickNoteBodyRequest>>,
    mut state: ResMut<AnnotationState>,
) {
    state.quick_note_draft = trigger.event().payload.body.clone();
    state.dirty_ui = true;
}

fn on_create(trigger: On<UiInput<AnnotationCreateRequest>>, mut records: AnnotationRecords) {
    let req = &trigger.event().payload;
    if records
        .create(req.anchor.clone(), req.body.clone())
        .is_some()
    {
        records.state.quick_note_draft.clear();
    }
}

fn on_update(
    trigger: On<UiInput<AnnotationUpdateRequest>>,
    mut records: Query<&mut AnnotationRecord>,
    mut state: ResMut<AnnotationState>,
) {
    let req = &trigger.event().payload;
    let trimmed = req.body.trim().to_string();
    if trimmed.is_empty() {
        return;
    }
    for mut record in &mut records {
        if record.item.id == req.id {
            record.item.body = trimmed;
            record.item.updated_at_secs = WallTimestamp(SystemTime::now()).secs();
            state.dirty_store = true;
            state.dirty_ui = true;
            break;
        }
    }
}

fn on_status(
    trigger: On<UiInput<AnnotationStatusRequest>>,
    mut records: Query<&mut AnnotationRecord>,
    mut state: ResMut<AnnotationState>,
) {
    let req = &trigger.event().payload;
    for mut record in &mut records {
        if record.item.id == req.id {
            record.item.status = req.status;
            record.item.updated_at_secs = WallTimestamp(SystemTime::now()).secs();
            state.dirty_store = true;
            state.dirty_ui = true;
            break;
        }
    }
}

fn on_delete(
    trigger: On<UiInput<AnnotationDeleteRequest>>,
    records: Query<(Entity, &AnnotationRecord)>,
    mut state: ResMut<AnnotationState>,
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
    _trigger: On<UiInput<AnnotationClearResolvedRequest>>,
    records: Query<(Entity, &AnnotationRecord)>,
    mut state: ResMut<AnnotationState>,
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
