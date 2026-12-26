use super::ClipboardHandle;
use crate::edit::core::EditCoreItem;
use crate::edit::register::Registers;
use crate::edit::{EditCore, EditOutcome, RegisterValue};
use crate::host::navigation::CheckoutContext;
use crate::keymap::vim::{Recorded, VimKeymap};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
pub(crate) use commands::{
    AddCaretRequest, CompletionInsertRequest, ReshapeRequest, SelectOccurrencesRequest,
};
pub(super) use commands::{
    BeginBlockInsertRequest, ChangeRequest, CollapseCaretsRequest, CommittedTextRequest,
    FinishBlockInsertRequest, GotoMarkRequest, IncrementRequest, JumpRequest, MarkRequest,
    PasteTextRequest, SelectObjectRequest, SwapSelectionRequest,
};
pub(super) use motion::{
    ClearSearchHighlightRequest, DeleteLinesRequest, ModeRequest, SearchRequest, SearchWordRequest,
    SubstituteRequest, UndoTimeRequest, YankLinesRequest,
};
pub(crate) use motion::{MoveRequest, RedoRequest, SelectRequest, UndoRequest};
pub(super) use text::{
    DeleteBackRequest, DeleteForwardRequest, DeleteWordBackRequest, InsertNewlineRequest,
    InsertTabRequest, JoinLinesRequest, OpenLineRequest, OvertypeTextRequest, PutRequest,
    ReplaceCharRequest,
};
pub(crate) use text::{InsertTextRequest, OperatorRequest, ReplaceTextRequest};

mod commands;
mod motion;
mod text;

const NONE: u8 = 0;
const PER_CARET: u8 = 1 << 0;
const PREVIEW_ALLOWED: u8 = 1 << 1;
const CLIPBOARD_REGISTER: u8 = 1 << 2;
const RENDER_CURSOR: u8 = 1 << 3;
const CLOSE_FIND: u8 = 1 << 4;
const PRESERVES_VERTICAL: u8 = 1 << 5;

pub(crate) struct DocumentPlugin;

impl Plugin for DocumentPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            motion::MotionPlugin,
            text::TextPlugin,
            commands::CommandsPlugin,
        ));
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

#[derive(SystemParam)]
struct EditApply<'w, 's> {
    documents: Query<
        'w,
        's,
        (
            EditCore,
            Option<&'static mut VimKeymap>,
            Option<&'static super::FileViewport>,
        ),
    >,
    preview: CheckoutContext<'w, 's>,
    clipboard: Query<'w, 's, &'static ClipboardHandle>,
    commands: Commands<'w, 's>,
}

impl EditApply<'_, '_> {
    fn apply(
        &mut self,
        entity: Entity,
        document: Option<uuid::Uuid>,
        flags: u8,
        accepted_text: Option<&str>,
        mut op: impl FnMut(&mut EditCoreItem<'_, '_>) -> (bool, Option<RegisterValue>),
    ) {
        let Ok((mut core, mut parser, viewport)) = self.documents.get_mut(entity) else {
            return;
        };
        if document.is_some_and(|id| core.revision.identity != id) {
            return;
        }
        if flags & PREVIEW_ALLOWED == 0 && self.preview.read_only(entity, &core.buffer.path) {
            return;
        }
        if let Some(viewport) = viewport {
            core.viewport.rows = viewport.rows;
            core.viewport.top_row = viewport.top_row;
        }
        if flags & CLIPBOARD_REGISTER != 0
            && self.clipboard.iter().next().is_some_and(|handle| handle.0)
            && let Some(text) = vmux_ecs::clipboard::Clipboard::read_text()
            && text != core.registers.clipboard_shadow
        {
            core.registers.clipboard_shadow.clone_from(&text);
            core.registers
                .slots
                .insert(Registers::UNNAMED, RegisterValue::charwise(text));
        }
        if let Some(text) = accepted_text
            && (text.is_empty() || !core.mode.value.accepts_text())
        {
            return;
        }
        let before = core.carets.selections.clone();
        let before_mode = core.mode.value;
        let before_dirty = core.revision.dirty;
        let was_active = core.carets.active;
        let per_caret = flags & PER_CARET != 0;
        let mut order = vec![was_active];
        if per_caret {
            order = (0..core.carets.selections.len()).collect();
            order.sort_by_key(|&i| std::cmp::Reverse(core.carets.selections[i].range().start));
        }
        let mut outcome = EditOutcome::default();
        core.transaction.in_sweep = per_caret && order.len() > 1;
        core.transaction.sweep_snapshotted = false;
        for index in order {
            core.carets.active = index;
            if flags & PRESERVES_VERTICAL == 0 {
                core.forget_vertical();
            }
            let (changed, yank) = op(&mut core);
            outcome.text_changed |= changed;
            if yank.is_some() {
                outcome.yank = yank;
            }
        }
        if outcome.text_changed
            && let Some(text) = accepted_text
            && let Some(parser) = parser.as_mut()
        {
            if !parser.replaying {
                if let Some((_, body)) = parser.macro_record.as_mut() {
                    body.push(Recorded::text(text.to_string()));
                }
                if parser.block_insert.is_some() {
                    parser.block_text.push_str(text);
                }
                parser.pending_change.push(Recorded::text(text.to_string()));
                parser.in_change = true;
            }
            self.commands
                .trigger(super::WikiCompletionRequest::from(entity));
        }
        core.transaction.in_sweep = false;
        core.transaction.sweep_snapshotted = false;
        core.carets.active = was_active.min(core.carets.selections.len().saturating_sub(1));
        core.merge_overlapping_carets();
        outcome.sel_changed = core.carets.selections != before;
        outcome.mode_changed = core.mode.value != before_mode;
        outcome.dirty_changed = core.revision.dirty != before_dirty;
        if flags & CLOSE_FIND != 0 {
            self.commands
                .trigger(super::FileFindCloseRequest::from(entity));
        }
        let cursor_changed =
            outcome.sel_changed || outcome.mode_changed || flags & RENDER_CURSOR != 0;
        self.commands.trigger(Edited {
            entity,
            cursor_changed,
            document: core.revision.identity,
            outcome,
        });
    }
}
