use bevy_app::prelude::*;
use bevy_ecs::prelude::*;

use super::{
    ApplyDocumentEdit, CLOSE_FIND, NONE, PER_CARET, PRESERVES_VERTICAL, PREVIEW_ALLOWED,
    RENDER_CURSOR,
};
use crate::edit::core::EditCoreItem;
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
pub(crate) struct MoveRequest {
    #[event_target]
    pub(crate) entity: Entity,
    pub(crate) document: Option<uuid::Uuid>,
    pub(crate) motion: Motion,
}

#[derive(EntityEvent, Clone)]
pub(crate) struct SelectRequest {
    #[event_target]
    pub(crate) entity: Entity,
    pub(crate) document: Option<uuid::Uuid>,
    pub(crate) motion: Motion,
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct ModeRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) mode: EditMode,
}

#[derive(EntityEvent, Clone)]
pub(crate) struct UndoRequest {
    #[event_target]
    pub(crate) entity: Entity,
    pub(crate) document: Option<uuid::Uuid>,
}

#[derive(EntityEvent, Clone)]
pub(crate) struct RedoRequest {
    #[event_target]
    pub(crate) entity: Entity,
    pub(crate) document: Option<uuid::Uuid>,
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

fn on_move(trigger: On<MoveRequest>, mut commands: Commands) {
    let event = trigger.event();
    let motion = event.motion;
    let vertical = if matches!(
        motion,
        Motion::Up | Motion::Down | Motion::PageUp | Motion::PageDown
    ) {
        PRESERVES_VERTICAL
    } else {
        NONE
    };
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: event.document,
        flags: PER_CARET | PREVIEW_ALLOWED | vertical,
        accepted_text: None,
        op: move |core: &mut EditCoreItem<'_, '_>| core.move_caret(motion),
    });
}

fn on_select(trigger: On<SelectRequest>, mut commands: Commands) {
    let event = trigger.event();
    let motion = event.motion;
    let vertical = if matches!(
        motion,
        Motion::Up | Motion::Down | Motion::PageUp | Motion::PageDown
    ) {
        PRESERVES_VERTICAL
    } else {
        NONE
    };
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: event.document,
        flags: PER_CARET | PREVIEW_ALLOWED | vertical,
        accepted_text: None,
        op: move |core: &mut EditCoreItem<'_, '_>| core.select_caret(motion),
    });
}

fn on_mode(trigger: On<ModeRequest>, mut commands: Commands) {
    let event = trigger.event();
    let mode = event.mode;
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: event.document,
        flags: PREVIEW_ALLOWED,
        accepted_text: None,
        op: move |core: &mut EditCoreItem<'_, '_>| core.set_mode(mode),
    });
}

fn on_undo(trigger: On<UndoRequest>, mut commands: Commands) {
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: trigger.event().document,
        flags: NONE,
        accepted_text: None,
        op: |core: &mut EditCoreItem<'_, '_>| core.undo(),
    });
}

fn on_redo(trigger: On<RedoRequest>, mut commands: Commands) {
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: trigger.event().document,
        flags: NONE,
        accepted_text: None,
        op: |core: &mut EditCoreItem<'_, '_>| core.redo(),
    });
}

fn on_undo_time(trigger: On<UndoTimeRequest>, mut commands: Commands) {
    let event = trigger.event();
    let (forward, count) = (event.forward, event.count);
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: event.document,
        flags: NONE,
        accepted_text: None,
        op: move |core: &mut EditCoreItem<'_, '_>| core.undo_time(forward, count),
    });
}

fn on_search(trigger: On<SearchRequest>, mut commands: Commands) {
    let event = trigger.event();
    let pattern = event.pattern.clone();
    let forward = event.forward;
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: event.document,
        flags: PREVIEW_ALLOWED | RENDER_CURSOR,
        accepted_text: None,
        op: move |core: &mut EditCoreItem<'_, '_>| core.set_search(pattern.clone(), forward),
    });
}

fn on_search_word(trigger: On<SearchWordRequest>, mut commands: Commands) {
    let event = trigger.event();
    let forward = event.forward;
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: event.document,
        flags: PREVIEW_ALLOWED | RENDER_CURSOR,
        accepted_text: None,
        op: move |core: &mut EditCoreItem<'_, '_>| core.search_word(forward),
    });
}

fn on_clear_search_highlight(trigger: On<ClearSearchHighlightRequest>, mut commands: Commands) {
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: trigger.event().document,
        flags: PREVIEW_ALLOWED | RENDER_CURSOR | CLOSE_FIND,
        accepted_text: None,
        op: |core: &mut EditCoreItem<'_, '_>| core.clear_search(),
    });
}

fn on_substitute(trigger: On<SubstituteRequest>, mut commands: Commands) {
    let event = trigger.event();
    let range = event.range;
    let pattern = event.pattern.clone();
    let replacement = event.replacement.clone();
    let all = event.all;
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: event.document,
        flags: NONE,
        accepted_text: None,
        op: move |core: &mut EditCoreItem<'_, '_>| {
            core.substitution(range, pattern.clone(), replacement.clone(), all)
        },
    });
}

fn on_delete_lines(trigger: On<DeleteLinesRequest>, mut commands: Commands) {
    let event = trigger.event();
    let range = event.range;
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: event.document,
        flags: NONE,
        accepted_text: None,
        op: move |core: &mut EditCoreItem<'_, '_>| core.delete_lines(range),
    });
}

fn on_yank_lines(trigger: On<YankLinesRequest>, mut commands: Commands) {
    let event = trigger.event();
    let range = event.range;
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: event.document,
        flags: PREVIEW_ALLOWED,
        accepted_text: None,
        op: move |core: &mut EditCoreItem<'_, '_>| core.yank_lines(range),
    });
}
