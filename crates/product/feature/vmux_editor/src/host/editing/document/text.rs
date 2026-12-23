use bevy_app::prelude::*;
use bevy_ecs::prelude::*;

use super::{CLIPBOARD_REGISTER, EditApply, NONE, PER_CARET};
use crate::edit::{Operator, Target};

pub(super) struct TextPlugin;

impl Plugin for TextPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(on_insert)
            .add_observer(on_overtype)
            .add_observer(on_replace)
            .add_observer(on_insert_newline)
            .add_observer(on_insert_tab)
            .add_observer(on_delete_back)
            .add_observer(on_delete_forward)
            .add_observer(on_delete_word_back)
            .add_observer(on_operator)
            .add_observer(on_put)
            .add_observer(on_replace_char)
            .add_observer(on_join_lines)
            .add_observer(on_open_line);
    }
}

#[derive(EntityEvent, Clone)]
pub(crate) struct InsertTextRequest {
    #[event_target]
    pub(crate) entity: Entity,
    pub(crate) document: Option<uuid::Uuid>,
    pub(crate) text: String,
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct OvertypeTextRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) text: String,
}

#[derive(EntityEvent, Clone)]
pub(crate) struct ReplaceTextRequest {
    #[event_target]
    pub(crate) entity: Entity,
    pub(crate) document: Option<uuid::Uuid>,
    pub(crate) text: String,
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct InsertNewlineRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct InsertTabRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct DeleteBackRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct DeleteForwardRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct DeleteWordBackRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
}

#[derive(EntityEvent, Clone)]
pub(crate) struct OperatorRequest {
    #[event_target]
    pub(crate) entity: Entity,
    pub(crate) document: Option<uuid::Uuid>,
    pub(crate) operator: Operator,
    pub(crate) target: Target,
    pub(crate) register: Option<char>,
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct PutRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) before: bool,
    pub(in crate::host::editing) count: usize,
    pub(in crate::host::editing) register: Option<char>,
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct ReplaceCharRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) ch: char,
    pub(in crate::host::editing) count: usize,
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct JoinLinesRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) count: usize,
    pub(in crate::host::editing) spaces: bool,
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct OpenLineRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) above: bool,
}

fn on_insert(trigger: On<InsertTextRequest>, mut apply: EditApply) {
    let event = trigger.event();
    apply.apply(
        trigger.event_target(),
        event.document,
        PER_CARET,
        None,
        |core| core.insert(event.text.clone()),
    );
}

fn on_overtype(trigger: On<OvertypeTextRequest>, mut apply: EditApply) {
    let event = trigger.event();
    apply.apply(
        trigger.event_target(),
        event.document,
        PER_CARET,
        None,
        |core| core.overtype(event.text.clone()),
    );
}

fn on_replace(trigger: On<ReplaceTextRequest>, mut apply: EditApply) {
    let event = trigger.event();
    apply.apply(trigger.event_target(), event.document, NONE, None, |core| {
        core.replace(event.text.clone())
    });
}

fn on_insert_newline(trigger: On<InsertNewlineRequest>, mut apply: EditApply) {
    let event = trigger.event();
    apply.apply(
        trigger.event_target(),
        event.document,
        PER_CARET,
        None,
        |core| core.newline(),
    );
}

fn on_insert_tab(trigger: On<InsertTabRequest>, mut apply: EditApply) {
    let event = trigger.event();
    apply.apply(
        trigger.event_target(),
        event.document,
        PER_CARET,
        None,
        |core| core.tab(),
    );
}

fn on_delete_back(trigger: On<DeleteBackRequest>, mut apply: EditApply) {
    let event = trigger.event();
    apply.apply(
        trigger.event_target(),
        event.document,
        PER_CARET,
        None,
        |core| core.backspace(),
    );
}

fn on_delete_forward(trigger: On<DeleteForwardRequest>, mut apply: EditApply) {
    let event = trigger.event();
    apply.apply(
        trigger.event_target(),
        event.document,
        PER_CARET,
        None,
        |core| core.delete_forward(),
    );
}

fn on_delete_word_back(trigger: On<DeleteWordBackRequest>, mut apply: EditApply) {
    let event = trigger.event();
    apply.apply(
        trigger.event_target(),
        event.document,
        PER_CARET,
        None,
        |core| core.delete_word_back(),
    );
}

fn on_operator(trigger: On<OperatorRequest>, mut apply: EditApply) {
    let event = trigger.event();
    apply.apply(trigger.event_target(), event.document, NONE, None, |core| {
        core.operate(event.operator, event.target, event.register)
    });
}

fn on_put(trigger: On<PutRequest>, mut apply: EditApply) {
    let event = trigger.event();
    apply.apply(
        trigger.event_target(),
        event.document,
        CLIPBOARD_REGISTER,
        None,
        |core| core.put(event.before, event.count, event.register),
    );
}

fn on_replace_char(trigger: On<ReplaceCharRequest>, mut apply: EditApply) {
    let event = trigger.event();
    apply.apply(
        trigger.event_target(),
        event.document,
        PER_CARET,
        None,
        |core| core.replace_char(event.ch, event.count),
    );
}

fn on_join_lines(trigger: On<JoinLinesRequest>, mut apply: EditApply) {
    let event = trigger.event();
    apply.apply(trigger.event_target(), event.document, NONE, None, |core| {
        core.join_lines(event.count, event.spaces)
    });
}

fn on_open_line(trigger: On<OpenLineRequest>, mut apply: EditApply) {
    let event = trigger.event();
    apply.apply(trigger.event_target(), event.document, NONE, None, |core| {
        core.open_line(event.above)
    });
}
