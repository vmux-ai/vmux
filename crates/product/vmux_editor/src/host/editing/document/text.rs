use bevy_app::prelude::*;
use bevy_ecs::prelude::*;

use super::{ApplyDocumentEdit, CLIPBOARD_REGISTER, NONE, PER_CARET};
use crate::edit::core::EditCoreItem;
use crate::edit::{EditOutcome, Operator, Target};

#[derive(Clone, Copy)]
pub(crate) struct TextInserted(pub(crate) bool);

#[derive(Clone, Copy)]
pub(crate) struct TextOvertyped(pub(crate) bool);

#[derive(Clone, Copy)]
pub(crate) struct TextReplaced(pub(crate) bool);

#[derive(Clone, Copy)]
pub(crate) struct BackspaceApplied(pub(crate) bool);

#[derive(Clone, Copy)]
pub(crate) struct ForwardDeleteApplied(pub(crate) bool);

#[derive(Clone, Copy)]
pub(crate) struct WordBackDeleteApplied(pub(crate) bool);

#[derive(Clone, Copy)]
pub(crate) struct PutApplied(pub(crate) bool);

#[derive(Clone, Copy)]
pub(crate) struct CharReplaced(pub(crate) bool);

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

fn on_insert(trigger: On<InsertTextRequest>, mut commands: Commands) {
    let event = trigger.event();
    let text = event.text.clone();
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: event.document,
        flags: PER_CARET,
        accepted_text: None,
        op: move |core: &mut EditCoreItem<'_, '_>| {
            (TextInserted::from((core, text.as_str())).0, None)
        },
    });
}

fn on_overtype(trigger: On<OvertypeTextRequest>, mut commands: Commands) {
    let event = trigger.event();
    let text = event.text.clone();
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: event.document,
        flags: PER_CARET,
        accepted_text: None,
        op: move |core: &mut EditCoreItem<'_, '_>| {
            (TextOvertyped::from((core, text.as_str())).0, None)
        },
    });
}

fn on_replace(trigger: On<ReplaceTextRequest>, mut commands: Commands) {
    let event = trigger.event();
    let text = event.text.clone();
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: event.document,
        flags: NONE,
        accepted_text: None,
        op: move |core: &mut EditCoreItem<'_, '_>| {
            (TextReplaced::from((core, text.as_str())).0, None)
        },
    });
}

fn on_insert_newline(trigger: On<InsertNewlineRequest>, mut commands: Commands) {
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: trigger.event().document,
        flags: PER_CARET,
        accepted_text: None,
        op: |core: &mut EditCoreItem<'_, '_>| (TextInserted::from((core, "\n")).0, None),
    });
}

fn on_insert_tab(trigger: On<InsertTabRequest>, mut commands: Commands) {
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: trigger.event().document,
        flags: PER_CARET,
        accepted_text: None,
        op: |core: &mut EditCoreItem<'_, '_>| (TextInserted::from((core, "\t")).0, None),
    });
}

fn on_delete_back(trigger: On<DeleteBackRequest>, mut commands: Commands) {
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: trigger.event().document,
        flags: PER_CARET,
        accepted_text: None,
        op: |core: &mut EditCoreItem<'_, '_>| (BackspaceApplied::from(core).0, None),
    });
}

fn on_delete_forward(trigger: On<DeleteForwardRequest>, mut commands: Commands) {
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: trigger.event().document,
        flags: PER_CARET,
        accepted_text: None,
        op: |core: &mut EditCoreItem<'_, '_>| (ForwardDeleteApplied::from(core).0, None),
    });
}

fn on_delete_word_back(trigger: On<DeleteWordBackRequest>, mut commands: Commands) {
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: trigger.event().document,
        flags: PER_CARET,
        accepted_text: None,
        op: |core: &mut EditCoreItem<'_, '_>| (WordBackDeleteApplied::from(core).0, None),
    });
}

fn on_operator(trigger: On<OperatorRequest>, mut commands: Commands) {
    let event = trigger.event();
    let (operator, target, register) = (event.operator, event.target, event.register);
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: event.document,
        flags: NONE,
        accepted_text: None,
        op: move |core: &mut EditCoreItem<'_, '_>| {
            let outcome = EditOutcome::from((core, operator, target, register));
            (outcome.text_changed, outcome.yank)
        },
    });
}

fn on_put(trigger: On<PutRequest>, mut commands: Commands) {
    let event = trigger.event();
    let (before, count, register) = (event.before, event.count, event.register);
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: event.document,
        flags: CLIPBOARD_REGISTER,
        accepted_text: None,
        op: move |core: &mut EditCoreItem<'_, '_>| {
            (PutApplied::from((core, before, count, register)).0, None)
        },
    });
}

fn on_replace_char(trigger: On<ReplaceCharRequest>, mut commands: Commands) {
    let event = trigger.event();
    let (ch, count) = (event.ch, event.count);
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: event.document,
        flags: PER_CARET,
        accepted_text: None,
        op: move |core: &mut EditCoreItem<'_, '_>| (CharReplaced::from((core, ch, count)).0, None),
    });
}

#[derive(Clone, Copy)]
pub(crate) struct LinesJoined(pub(crate) bool);

#[derive(Clone, Copy)]
pub(crate) struct LineOpened(pub(crate) bool);

fn on_join_lines(trigger: On<JoinLinesRequest>, mut commands: Commands) {
    let event = trigger.event();
    let (count, spaces) = (event.count, event.spaces);
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: event.document,
        flags: NONE,
        accepted_text: None,
        op: move |core: &mut EditCoreItem<'_, '_>| {
            (LinesJoined::from((core, count, spaces)).0, None)
        },
    });
}

fn on_open_line(trigger: On<OpenLineRequest>, mut commands: Commands) {
    let event = trigger.event();
    let above = event.above;
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: event.document,
        flags: NONE,
        accepted_text: None,
        op: move |core: &mut EditCoreItem<'_, '_>| (LineOpened::from((core, above)).0, None),
    });
}
