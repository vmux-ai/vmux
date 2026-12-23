use bevy_app::prelude::*;
use bevy_ecs::prelude::*;

use super::{EditApply, NONE, PER_CARET, PREVIEW_ALLOWED};
use crate::edit::EditMode;

pub(super) struct CommandsPlugin;

impl Plugin for CommandsPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(on_reshape)
            .add_observer(on_mark)
            .add_observer(on_goto_mark)
            .add_observer(on_jump)
            .add_observer(on_change)
            .add_observer(on_begin_block_insert)
            .add_observer(on_finish_block_insert)
            .add_observer(on_increment)
            .add_observer(on_swap_selection)
            .add_observer(on_select_object)
            .add_observer(on_select_occurrences)
            .add_observer(on_collapse_carets)
            .add_observer(on_add_caret)
            .add_observer(on_paste_text)
            .add_observer(on_committed_text)
            .add_observer(on_completion_insert);
    }
}

#[derive(EntityEvent, Clone)]
pub(crate) struct ReshapeRequest {
    #[event_target]
    pub(crate) entity: Entity,
    pub(crate) document: Option<uuid::Uuid>,
    pub(crate) shape: crate::shape::BufferShape,
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct MarkRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) name: char,
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct GotoMarkRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) name: char,
    pub(in crate::host::editing) linewise: bool,
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct JumpRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) back: bool,
    pub(in crate::host::editing) count: usize,
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct ChangeRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) back: bool,
    pub(in crate::host::editing) count: usize,
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct BeginBlockInsertRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) after: bool,
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct FinishBlockInsertRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) text: String,
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct IncrementRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) delta: i64,
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct SwapSelectionRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct SelectObjectRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) object: crate::edit::TextObject,
}

#[derive(EntityEvent, Clone)]
pub(crate) struct SelectOccurrencesRequest {
    #[event_target]
    pub(crate) entity: Entity,
    pub(crate) document: Option<uuid::Uuid>,
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct CollapseCaretsRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct AddCaretRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) direction: crate::edit::command::VerticalDirection,
}

#[derive(EntityEvent)]
pub(in crate::host::editing) struct PasteTextRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) text: String,
}

#[derive(EntityEvent)]
pub(in crate::host::editing) struct CommittedTextRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) text: String,
}

#[derive(EntityEvent)]
pub(crate) struct CompletionInsertRequest {
    #[event_target]
    pub(crate) entity: Entity,
    pub(crate) document: Option<uuid::Uuid>,
    pub(crate) text: String,
    pub(crate) line: u32,
    pub(crate) replace_from_col: u32,
}

fn on_reshape(trigger: On<ReshapeRequest>, mut apply: EditApply) {
    let event = trigger.event();
    apply.apply(trigger.event_target(), event.document, NONE, None, |core| {
        core.reshape_document(event.shape)
    });
}

fn on_mark(trigger: On<MarkRequest>, mut apply: EditApply) {
    let event = trigger.event();
    apply.apply(
        trigger.event_target(),
        event.document,
        PREVIEW_ALLOWED,
        None,
        |core| core.set_mark(event.name),
    );
}

fn on_goto_mark(trigger: On<GotoMarkRequest>, mut apply: EditApply) {
    let event = trigger.event();
    apply.apply(
        trigger.event_target(),
        event.document,
        PREVIEW_ALLOWED,
        None,
        |core| core.goto_mark(event.name, event.linewise),
    );
}

fn on_jump(trigger: On<JumpRequest>, mut apply: EditApply) {
    let event = trigger.event();
    apply.apply(
        trigger.event_target(),
        event.document,
        PREVIEW_ALLOWED,
        None,
        |core| core.jump_list(event.back, event.count),
    );
}

fn on_change(trigger: On<ChangeRequest>, mut apply: EditApply) {
    let event = trigger.event();
    apply.apply(
        trigger.event_target(),
        event.document,
        PREVIEW_ALLOWED,
        None,
        |core| core.change_list(event.back, event.count),
    );
}

fn on_begin_block_insert(trigger: On<BeginBlockInsertRequest>, mut apply: EditApply) {
    let event = trigger.event();
    apply.apply(trigger.event_target(), event.document, NONE, None, |core| {
        core.begin_block(event.after)
    });
}

fn on_finish_block_insert(trigger: On<FinishBlockInsertRequest>, mut apply: EditApply) {
    let event = trigger.event();
    apply.apply(trigger.event_target(), event.document, NONE, None, |core| {
        core.finish_block(event.text.clone())
    });
}

fn on_increment(trigger: On<IncrementRequest>, mut apply: EditApply) {
    let event = trigger.event();
    apply.apply(trigger.event_target(), event.document, NONE, None, |core| {
        core.increment(event.delta)
    });
}

fn on_swap_selection(trigger: On<SwapSelectionRequest>, mut apply: EditApply) {
    let event = trigger.event();
    apply.apply(
        trigger.event_target(),
        event.document,
        PER_CARET | PREVIEW_ALLOWED,
        None,
        |core| core.swap_selection(),
    );
}

fn on_select_object(trigger: On<SelectObjectRequest>, mut apply: EditApply) {
    let event = trigger.event();
    apply.apply(
        trigger.event_target(),
        event.document,
        PER_CARET | PREVIEW_ALLOWED,
        None,
        |core| core.select_object(event.object),
    );
}

fn on_select_occurrences(trigger: On<SelectOccurrencesRequest>, mut apply: EditApply) {
    let event = trigger.event();
    apply.apply(
        trigger.event_target(),
        event.document,
        PREVIEW_ALLOWED,
        None,
        |core| core.select_occurrences(),
    );
}

fn on_collapse_carets(trigger: On<CollapseCaretsRequest>, mut apply: EditApply) {
    let event = trigger.event();
    apply.apply(
        trigger.event_target(),
        event.document,
        PREVIEW_ALLOWED,
        None,
        |core| core.collapse(),
    );
}

fn on_add_caret(trigger: On<AddCaretRequest>, mut apply: EditApply) {
    let event = trigger.event();
    apply.apply(
        trigger.event_target(),
        event.document,
        PREVIEW_ALLOWED,
        None,
        |core| core.add_caret(event.direction),
    );
}

fn on_paste_text(trigger: On<PasteTextRequest>, mut apply: EditApply) {
    let event = trigger.event();
    apply.apply(
        trigger.event_target(),
        event.document,
        PER_CARET,
        None,
        |core| (core.paste(&event.text), None),
    );
}

fn on_committed_text(trigger: On<CommittedTextRequest>, mut apply: EditApply) {
    let event = trigger.event();
    apply.apply(
        trigger.event_target(),
        event.document,
        PER_CARET,
        Some(&event.text),
        |core| {
            if core.mode.value == EditMode::Replace {
                core.overtype(event.text.clone())
            } else {
                core.insert(event.text.clone())
            }
        },
    );
}

fn on_completion_insert(trigger: On<CompletionInsertRequest>, mut apply: EditApply) {
    let event = trigger.event();
    apply.apply(trigger.event_target(), event.document, NONE, None, |core| {
        let start = crate::host::edit::buffer::BufferOffset::from((
            &core.buffer,
            crate::host::edit::buffer::BufferCoords(
                event.line as usize,
                event.replace_from_col as usize,
            ),
        ))
        .0;
        let head = core.primary().head;
        core.carets.selections = vec![crate::edit::Selection {
            anchor: start.min(head),
            head: start.max(head),
        }];
        core.insert(event.text.clone())
    });
}
