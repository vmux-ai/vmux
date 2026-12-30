use bevy_app::prelude::*;
use bevy_ecs::prelude::*;

use super::{ApplyDocumentEdit, NONE, PER_CARET, PREVIEW_ALLOWED, TextInserted, TextOvertyped};
use crate::edit::EditMode;
use crate::edit::command::VerticalDirection;
use crate::edit::core::{EditCoreItem, PrimarySelection};
use crate::host::edit::buffer::{BufferCoords, BufferOffset};

#[derive(Clone, Copy)]
pub(crate) struct DocumentReshaped(pub(crate) bool);

#[derive(Clone, Copy)]
pub(crate) struct MarkSet(pub(crate) bool);

#[derive(Clone, Copy)]
pub(crate) struct MarkJumped(pub(crate) bool);

#[derive(Clone, Copy)]
pub(crate) struct JumpListNavigated(pub(crate) bool);

#[derive(Clone, Copy)]
pub(crate) struct ChangeListNavigated(pub(crate) bool);

#[derive(Clone, Copy)]
pub(crate) struct BlockInsertStarted(pub(crate) bool);

#[derive(Clone, Copy)]
pub(crate) struct BlockInsertFinished(pub(crate) bool);

#[derive(Clone, Copy)]
pub(crate) struct NumberIncremented(pub(crate) bool);

#[derive(Clone, Copy)]
pub(crate) struct SelectionSwapped(pub(crate) bool);

#[derive(Clone, Copy)]
pub(crate) struct TextPasted(pub(crate) bool);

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
pub(crate) struct AddCaretRequest {
    #[event_target]
    pub(crate) entity: Entity,
    pub(crate) document: Option<uuid::Uuid>,
    pub(crate) direction: VerticalDirection,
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

fn on_reshape(trigger: On<ReshapeRequest>, mut commands: Commands) {
    let event = trigger.event();
    let shape = event.shape;
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: event.document,
        flags: NONE,
        accepted_text: None,
        op: move |core: &mut EditCoreItem<'_, '_>| (DocumentReshaped::from((core, shape)).0, None),
    });
}

fn on_mark(trigger: On<MarkRequest>, mut commands: Commands) {
    let event = trigger.event();
    let name = event.name;
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: event.document,
        flags: PREVIEW_ALLOWED,
        accepted_text: None,
        op: move |core: &mut EditCoreItem<'_, '_>| (MarkSet::from((core, name)).0, None),
    });
}

fn on_goto_mark(trigger: On<GotoMarkRequest>, mut commands: Commands) {
    let event = trigger.event();
    let (name, linewise) = (event.name, event.linewise);
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: event.document,
        flags: PREVIEW_ALLOWED,
        accepted_text: None,
        op: move |core: &mut EditCoreItem<'_, '_>| {
            (MarkJumped::from((core, name, linewise)).0, None)
        },
    });
}

fn on_jump(trigger: On<JumpRequest>, mut commands: Commands) {
    let event = trigger.event();
    let (back, count) = (event.back, event.count);
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: event.document,
        flags: PREVIEW_ALLOWED,
        accepted_text: None,
        op: move |core: &mut EditCoreItem<'_, '_>| {
            (JumpListNavigated::from((core, back, count)).0, None)
        },
    });
}

fn on_change(trigger: On<ChangeRequest>, mut commands: Commands) {
    let event = trigger.event();
    let (back, count) = (event.back, event.count);
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: event.document,
        flags: PREVIEW_ALLOWED,
        accepted_text: None,
        op: move |core: &mut EditCoreItem<'_, '_>| {
            (ChangeListNavigated::from((core, back, count)).0, None)
        },
    });
}

fn on_begin_block_insert(trigger: On<BeginBlockInsertRequest>, mut commands: Commands) {
    let event = trigger.event();
    let after = event.after;
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: event.document,
        flags: NONE,
        accepted_text: None,
        op: move |core: &mut EditCoreItem<'_, '_>| {
            (BlockInsertStarted::from((core, after)).0, None)
        },
    });
}

fn on_finish_block_insert(trigger: On<FinishBlockInsertRequest>, mut commands: Commands) {
    let event = trigger.event();
    let text = event.text.clone();
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: event.document,
        flags: NONE,
        accepted_text: None,
        op: move |core: &mut EditCoreItem<'_, '_>| {
            (BlockInsertFinished::from((core, text.as_str())).0, None)
        },
    });
}

fn on_increment(trigger: On<IncrementRequest>, mut commands: Commands) {
    let event = trigger.event();
    let delta = event.delta;
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: event.document,
        flags: NONE,
        accepted_text: None,
        op: move |core: &mut EditCoreItem<'_, '_>| (NumberIncremented::from((core, delta)).0, None),
    });
}

fn on_swap_selection(trigger: On<SwapSelectionRequest>, mut commands: Commands) {
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: trigger.event().document,
        flags: PER_CARET | PREVIEW_ALLOWED,
        accepted_text: None,
        op: |core: &mut EditCoreItem<'_, '_>| (SelectionSwapped::from(core).0, None),
    });
}

pub(crate) struct ObjectSelected;

pub(crate) struct OccurrencesSelected;

pub(crate) struct CaretsCollapsed;

pub(crate) struct VerticalCaretAdded;

fn on_select_object(trigger: On<SelectObjectRequest>, mut commands: Commands) {
    let event = trigger.event();
    let object = event.object;
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: event.document,
        flags: PER_CARET | PREVIEW_ALLOWED,
        accepted_text: None,
        op: move |core: &mut EditCoreItem<'_, '_>| {
            let _ = ObjectSelected::from((core, object));
            (false, None)
        },
    });
}

fn on_select_occurrences(trigger: On<SelectOccurrencesRequest>, mut commands: Commands) {
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: trigger.event().document,
        flags: PREVIEW_ALLOWED,
        accepted_text: None,
        op: |core: &mut EditCoreItem<'_, '_>| {
            let _ = OccurrencesSelected::from(core);
            (false, None)
        },
    });
}

fn on_collapse_carets(trigger: On<CollapseCaretsRequest>, mut commands: Commands) {
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: trigger.event().document,
        flags: PREVIEW_ALLOWED,
        accepted_text: None,
        op: |core: &mut EditCoreItem<'_, '_>| {
            let _ = CaretsCollapsed::from(core);
            (false, None)
        },
    });
}

fn on_add_caret(trigger: On<AddCaretRequest>, mut commands: Commands) {
    let event = trigger.event();
    let direction = event.direction;
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: event.document,
        flags: PREVIEW_ALLOWED,
        accepted_text: None,
        op: move |core: &mut EditCoreItem<'_, '_>| {
            let _ = VerticalCaretAdded::from((core, direction));
            (false, None)
        },
    });
}

fn on_paste_text(trigger: On<PasteTextRequest>, mut commands: Commands) {
    let event = trigger.event();
    let text = event.text.clone();
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: event.document,
        flags: PER_CARET,
        accepted_text: None,
        op: move |core: &mut EditCoreItem<'_, '_>| {
            (TextPasted::from((core, text.as_str())).0, None)
        },
    });
}

fn on_committed_text(trigger: On<CommittedTextRequest>, mut commands: Commands) {
    let event = trigger.event();
    let text = event.text.clone();
    let accepted = text.clone();
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: event.document,
        flags: PER_CARET,
        accepted_text: Some(accepted),
        op: move |core: &mut EditCoreItem<'_, '_>| {
            if core.mode.value == EditMode::Replace {
                (TextOvertyped::from((core, text.as_str())).0, None)
            } else {
                (TextInserted::from((core, text.as_str())).0, None)
            }
        },
    });
}

fn on_completion_insert(trigger: On<CompletionInsertRequest>, mut commands: Commands) {
    let event = trigger.event();
    let (line, replace_from_col) = (event.line, event.replace_from_col);
    let text = event.text.clone();
    commands.queue(ApplyDocumentEdit {
        entity: trigger.event_target(),
        document: event.document,
        flags: NONE,
        accepted_text: None,
        op: move |core: &mut EditCoreItem<'_, '_>| {
            let start = BufferOffset::from((
                &core.buffer,
                BufferCoords(line as usize, replace_from_col as usize),
            ))
            .0;
            let head = PrimarySelection::from(&*core.carets).0.head;
            core.carets.selections = vec![crate::edit::Selection {
                anchor: start.min(head),
                head: start.max(head),
            }];
            (TextInserted::from((core, text.as_str())).0, None)
        },
    });
}
