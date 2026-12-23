use bevy_app::prelude::*;
use bevy_ecs::prelude::*;

use super::{
    CLOSE_FIND, EditApply, NONE, PER_CARET, PRESERVES_VERTICAL, PREVIEW_ALLOWED, RENDER_CURSOR,
};
use crate::edit::ex::ExRange;
use crate::edit::{EditMode, Motion};

pub(super) struct MotionPlugin;

impl Plugin for MotionPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(on_move)
            .add_observer(on_select)
            .add_observer(on_mode)
            .add_observer(on_undo)
            .add_observer(on_redo)
            .add_observer(on_undo_time)
            .add_observer(on_search)
            .add_observer(on_search_word)
            .add_observer(on_clear_search_highlight)
            .add_observer(on_substitute)
            .add_observer(on_delete_lines)
            .add_observer(on_yank_lines);
    }
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct MoveRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) motion: Motion,
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct SelectRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) motion: Motion,
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct ModeRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) mode: EditMode,
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct UndoRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct RedoRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct UndoTimeRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) forward: bool,
    pub(in crate::host::editing) count: usize,
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct SearchRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) pattern: String,
    pub(in crate::host::editing) forward: bool,
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct SearchWordRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) forward: bool,
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct ClearSearchHighlightRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct SubstituteRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) range: ExRange,
    pub(in crate::host::editing) pattern: String,
    pub(in crate::host::editing) replacement: String,
    pub(in crate::host::editing) all: bool,
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct DeleteLinesRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) range: ExRange,
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct YankLinesRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) range: ExRange,
}

fn on_move(trigger: On<MoveRequest>, mut apply: EditApply) {
    let event = trigger.event();
    let vertical = if matches!(
        event.motion,
        Motion::Up | Motion::Down | Motion::PageUp | Motion::PageDown
    ) {
        PRESERVES_VERTICAL
    } else {
        NONE
    };
    apply.apply(
        trigger.event_target(),
        event.document,
        PER_CARET | PREVIEW_ALLOWED | vertical,
        None,
        |core| core.move_caret(event.motion),
    );
}

fn on_select(trigger: On<SelectRequest>, mut apply: EditApply) {
    let event = trigger.event();
    let vertical = if matches!(
        event.motion,
        Motion::Up | Motion::Down | Motion::PageUp | Motion::PageDown
    ) {
        PRESERVES_VERTICAL
    } else {
        NONE
    };
    apply.apply(
        trigger.event_target(),
        event.document,
        PER_CARET | PREVIEW_ALLOWED | vertical,
        None,
        |core| core.select_caret(event.motion),
    );
}

fn on_mode(trigger: On<ModeRequest>, mut apply: EditApply) {
    let event = trigger.event();
    apply.apply(
        trigger.event_target(),
        event.document,
        PREVIEW_ALLOWED,
        None,
        |core| core.set_mode(event.mode),
    );
}

fn on_undo(trigger: On<UndoRequest>, mut apply: EditApply) {
    let event = trigger.event();
    apply.apply(trigger.event_target(), event.document, NONE, None, |core| {
        core.undo()
    });
}

fn on_redo(trigger: On<RedoRequest>, mut apply: EditApply) {
    let event = trigger.event();
    apply.apply(trigger.event_target(), event.document, NONE, None, |core| {
        core.redo()
    });
}

fn on_undo_time(trigger: On<UndoTimeRequest>, mut apply: EditApply) {
    let event = trigger.event();
    apply.apply(trigger.event_target(), event.document, NONE, None, |core| {
        core.undo_time(event.forward, event.count)
    });
}

fn on_search(trigger: On<SearchRequest>, mut apply: EditApply) {
    let event = trigger.event();
    apply.apply(
        trigger.event_target(),
        event.document,
        PREVIEW_ALLOWED | RENDER_CURSOR,
        None,
        |core| core.set_search(event.pattern.clone(), event.forward),
    );
}

fn on_search_word(trigger: On<SearchWordRequest>, mut apply: EditApply) {
    let event = trigger.event();
    apply.apply(
        trigger.event_target(),
        event.document,
        PREVIEW_ALLOWED | RENDER_CURSOR,
        None,
        |core| core.search_word(event.forward),
    );
}

fn on_clear_search_highlight(trigger: On<ClearSearchHighlightRequest>, mut apply: EditApply) {
    let event = trigger.event();
    apply.apply(
        trigger.event_target(),
        event.document,
        PREVIEW_ALLOWED | RENDER_CURSOR | CLOSE_FIND,
        None,
        |core| core.clear_search(),
    );
}

fn on_substitute(trigger: On<SubstituteRequest>, mut apply: EditApply) {
    let event = trigger.event();
    apply.apply(trigger.event_target(), event.document, NONE, None, |core| {
        core.substitution(
            event.range,
            event.pattern.clone(),
            event.replacement.clone(),
            event.all,
        )
    });
}

fn on_delete_lines(trigger: On<DeleteLinesRequest>, mut apply: EditApply) {
    let event = trigger.event();
    apply.apply(trigger.event_target(), event.document, NONE, None, |core| {
        core.delete_lines(event.range)
    });
}

fn on_yank_lines(trigger: On<YankLinesRequest>, mut apply: EditApply) {
    let event = trigger.event();
    apply.apply(
        trigger.event_target(),
        event.document,
        PREVIEW_ALLOWED,
        None,
        |core| core.yank_lines(event.range),
    );
}
