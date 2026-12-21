use super::PreviewAccess;
use crate::edit::core::EditCoreItem;
use crate::edit::{EditCore, EditOutcome};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
pub(super) use commands::{
    AddCaretRequest, BeginBlockInsertRequest, ChangeRequest, CollapseCaretsRequest,
    CommittedTextRequest, FinishBlockInsertRequest, GotoMarkRequest, IncrementRequest, JumpRequest,
    MarkRequest, PasteTextRequest, SelectObjectRequest, SwapSelectionRequest,
};
pub(crate) use commands::{CompletionInsertRequest, ReshapeRequest, SelectOccurrencesRequest};
pub(super) use motion::{
    ClearSearchHighlightRequest, DeleteLinesRequest, ModeRequest, MoveRequest, RedoRequest,
    SearchRequest, SearchWordRequest, SelectRequest, SubstituteRequest, UndoRequest,
    UndoTimeRequest, YankLinesRequest,
};
pub(super) use text::{
    DeleteBackRequest, DeleteForwardRequest, DeleteWordBackRequest, InsertNewlineRequest,
    InsertTabRequest, JoinLinesRequest, OpenLineRequest, OvertypeTextRequest, PutRequest,
    ReplaceCharRequest,
};
pub(crate) use text::{InsertTextRequest, OperatorRequest, ReplaceTextRequest};

mod commands;
mod motion;
mod text;

pub(crate) struct DocumentPlugin;

impl Plugin for DocumentPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(apply::<CompletionInsertRequest>);
        app.add_observer(apply::<CommittedTextRequest>);
        app.add_observer(apply::<PasteTextRequest>);
        app.add_observer(apply::<MoveRequest>);
        app.add_observer(apply::<SelectRequest>);
        app.add_observer(apply::<InsertTextRequest>);
        app.add_observer(apply::<OvertypeTextRequest>);
        app.add_observer(apply::<ReplaceTextRequest>);
        app.add_observer(apply::<InsertNewlineRequest>);
        app.add_observer(apply::<InsertTabRequest>);
        app.add_observer(apply::<DeleteBackRequest>);
        app.add_observer(apply::<DeleteForwardRequest>);
        app.add_observer(apply::<DeleteWordBackRequest>);
        app.add_observer(apply::<OperatorRequest>);
        app.add_observer(apply::<PutRequest>);
        app.add_observer(apply::<ReplaceCharRequest>);
        app.add_observer(apply::<JoinLinesRequest>);
        app.add_observer(apply::<OpenLineRequest>);
        app.add_observer(apply::<ModeRequest>);
        app.add_observer(apply::<UndoRequest>);
        app.add_observer(apply::<RedoRequest>);
        app.add_observer(apply::<UndoTimeRequest>);
        app.add_observer(apply::<SearchRequest>);
        app.add_observer(apply::<SearchWordRequest>);
        app.add_observer(apply::<ClearSearchHighlightRequest>);
        app.add_observer(apply::<SubstituteRequest>);
        app.add_observer(apply::<DeleteLinesRequest>);
        app.add_observer(apply::<YankLinesRequest>);
        app.add_observer(apply::<ReshapeRequest>);
        app.add_observer(apply::<MarkRequest>);
        app.add_observer(apply::<GotoMarkRequest>);
        app.add_observer(apply::<JumpRequest>);
        app.add_observer(apply::<ChangeRequest>);
        app.add_observer(apply::<BeginBlockInsertRequest>);
        app.add_observer(apply::<FinishBlockInsertRequest>);
        app.add_observer(apply::<IncrementRequest>);
        app.add_observer(apply::<SwapSelectionRequest>);
        app.add_observer(apply::<SelectObjectRequest>);
        app.add_observer(apply::<SelectOccurrencesRequest>);
        app.add_observer(apply::<CollapseCaretsRequest>);
        app.add_observer(apply::<AddCaretRequest>);
    }
}

#[derive(EntityEvent)]
pub(super) struct Edited {
    #[event_target]
    pub(super) entity: Entity,
    pub(super) document: uuid::Uuid,
    pub(super) outcome: EditOutcome,
    pub(super) cursor_changed: bool,
}

trait Intent: EntityEvent {
    const PER_CARET: bool;
    const PREVIEW_ALLOWED: bool;
    const CLIPBOARD_REGISTER: bool = false;
    const RENDER_CURSOR: bool = false;
    const CLOSE_FIND: bool = false;
    fn preserves_vertical(&self) -> bool {
        false
    }
    fn accepted_text(&self) -> Option<&str> {
        None
    }
    fn document(&self) -> Option<uuid::Uuid>;
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>);
}

fn apply<T: Intent>(
    trigger: On<T>,
    mut documents: Query<(
        EditCore,
        Option<&mut crate::keymap::vim::VimKeymap>,
        Option<&super::FileViewport>,
    )>,
    preview: PreviewAccess,
    mut clipboard: crate::host::delivery::Clipboard,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let request = trigger.event();
    let Ok((mut core, mut parser, viewport)) = documents.get_mut(entity) else {
        return;
    };
    if request
        .document()
        .is_some_and(|document| core.revision.identity != document)
    {
        return;
    }
    if !T::PREVIEW_ALLOWED && preview.read_only(entity, &core.buffer.path) {
        return;
    }
    if let Some(viewport) = viewport {
        core.viewport.rows = viewport.rows;
        core.viewport.top_row = viewport.top_row;
    }
    if T::CLIPBOARD_REGISTER
        && let Some(text) = clipboard.read(entity)
        && text != core.registers.clipboard_shadow
    {
        core.registers.clipboard_shadow.clone_from(&text);
        core.registers.slots.insert(
            crate::edit::register::Registers::UNNAMED,
            crate::edit::RegisterValue::charwise(text),
        );
    }
    if let Some(text) = request.accepted_text()
        && (text.is_empty() || !core.mode.value.accepts_text())
    {
        return;
    }
    let before = core.carets.selections.clone();
    let before_mode = core.mode.value;
    let before_dirty = core.revision.dirty;
    let was_active = core.carets.active;
    let mut order = vec![was_active];
    if T::PER_CARET {
        order = (0..core.carets.selections.len()).collect();
        order.sort_by_key(|&i| std::cmp::Reverse(core.carets.selections[i].range().start));
    }
    let mut outcome = EditOutcome::default();
    core.transaction.in_sweep = T::PER_CARET && order.len() > 1;
    core.transaction.sweep_snapshotted = false;
    for index in order {
        core.carets.active = index;
        if !request.preserves_vertical() {
            core.forget_vertical();
        }
        let (changed, yank) = request.applied(&mut core);
        outcome.text_changed |= changed;
        if yank.is_some() {
            outcome.yank = yank;
        }
    }
    if outcome.text_changed
        && let Some(text) = request.accepted_text()
        && let Some(parser) = parser.as_mut()
    {
        crate::keymap::Keymap::record_text(
            &mut crate::keymap::vim::VimInput {
                parser,
                mode: before_mode,
            },
            text,
        );
        commands.trigger(super::WikiCompletionRequest::from(entity));
    }
    core.transaction.in_sweep = false;
    core.transaction.sweep_snapshotted = false;
    core.carets.active = was_active.min(core.carets.selections.len().saturating_sub(1));
    core.merge_overlapping_carets();
    outcome.sel_changed = core.carets.selections != before;
    outcome.mode_changed = core.mode.value != before_mode;
    outcome.dirty_changed = core.revision.dirty != before_dirty;
    if T::CLOSE_FIND {
        commands.trigger(super::FileFindCloseRequest::from(entity));
    }
    let cursor_changed = outcome.sel_changed || outcome.mode_changed || T::RENDER_CURSOR;
    commands.trigger(Edited {
        entity,
        cursor_changed,
        document: core.revision.identity,
        outcome,
    });
}
