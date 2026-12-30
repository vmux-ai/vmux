use std::cmp::Reverse;
use std::ops::Range;

use super::ClipboardHandle;
use crate::edit::core::EditCoreItem;
use crate::edit::register::Registers;
use crate::edit::{EditCore, EditOutcome, RegisterValue};
use crate::host::navigation::{CheckoutPreview, CheckoutTab, ReadOnlyPreview};
use crate::keymap::vim::{Recorded, VimKeymap};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemState;
pub(crate) use commands::{
    AddCaretRequest, BlockInsertFinished, BlockInsertStarted, CaretsCollapsed, ChangeListNavigated,
    CompletionInsertRequest, DocumentReshaped, JumpListNavigated, MarkJumped, MarkSet,
    NumberIncremented, ObjectSelected, OccurrencesSelected, ReshapeRequest,
    SelectOccurrencesRequest, SelectionSwapped, TextPasted, VerticalCaretAdded,
};
pub(super) use commands::{
    BeginBlockInsertRequest, ChangeRequest, CollapseCaretsRequest, CommittedTextRequest,
    FinishBlockInsertRequest, GotoMarkRequest, IncrementRequest, JumpRequest, MarkRequest,
    PasteTextRequest, SelectObjectRequest, SwapSelectionRequest,
};
pub(crate) use motion::{
    CaretMoved, CaretSelected, LinesDeleted, ModeChanged, MoveRequest, RedoApplied, RedoRequest,
    SearchCleared, SearchSet, SelectRequest, SubstitutionApplied, UndoApplied, UndoRequest,
    UndoTimeApplied, WordSearched,
};
pub(super) use motion::{
    ClearSearchHighlightRequest, DeleteLinesRequest, ModeRequest, SearchRequest, SearchWordRequest,
    SubstituteRequest, UndoTimeRequest, YankLinesRequest,
};
pub(crate) use text::{
    BackspaceApplied, CharReplaced, ForwardDeleteApplied, InsertTextRequest, LineOpened,
    LinesJoined, OperatorRequest, PutApplied, ReplaceTextRequest, TextInserted, TextOvertyped,
    TextReplaced, WordBackDeleteApplied,
};
pub(super) use text::{
    DeleteBackRequest, DeleteForwardRequest, DeleteWordBackRequest, InsertNewlineRequest,
    InsertTabRequest, JoinLinesRequest, OpenLineRequest, OvertypeTextRequest, PutRequest,
    ReplaceCharRequest,
};
use vmux_api::editor::EditMode;
use vmux_contract::layout::tab::TabHierarchy;
use vmux_ecs::clipboard::Clipboard;
use vmux_git::RepoInfoCache;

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

pub(super) struct ApplyDocumentEdit<F> {
    pub(super) entity: Entity,
    pub(super) document: Option<uuid::Uuid>,
    pub(super) flags: u8,
    pub(super) accepted_text: Option<String>,
    pub(super) op: F,
}

struct AcceptedTextRecorded;

impl From<(&mut VimKeymap, &str)> for AcceptedTextRecorded {
    fn from((parser, text): (&mut VimKeymap, &str)) -> Self {
        if !parser.replaying {
            if let Some((_, body)) = parser.macro_record.as_mut() {
                body.push(Recorded::from(text.to_string()));
            }
            if parser.block_insert.is_some() {
                parser.block_text.push_str(text);
            }
            parser.pending_change.push(Recorded::from(text.to_string()));
            parser.in_change = true;
        }
        Self
    }
}

pub(crate) struct VerticalForgotten;

pub(crate) struct OverlappingCaretsMerged;

pub(crate) struct SearchMatchesRefreshed;

struct CaretSweep<'a, 'b, 'c, F> {
    core: &'a mut EditCoreItem<'b, 'c>,
    flags: u8,
    op: &'a mut F,
}

impl<F> From<CaretSweep<'_, '_, '_, F>> for EditOutcome
where
    F: FnMut(&mut EditCoreItem<'_, '_>) -> (bool, Option<RegisterValue>),
{
    fn from(sweep: CaretSweep<'_, '_, '_, F>) -> Self {
        let core = sweep.core;
        let (before, before_mode, before_dirty, was_active) = (
            core.carets.selections.clone(),
            core.mode.value,
            core.revision.dirty,
            core.carets.active,
        );
        let per_caret = sweep.flags & PER_CARET != 0;
        let mut order = vec![was_active];
        if per_caret {
            order = (0..core.carets.selections.len()).collect();
            order.sort_by_key(|&i| Reverse(Range::from(core.carets.selections[i]).start));
        }
        let mut outcome = EditOutcome::default();
        core.transaction.in_sweep = per_caret && order.len() > 1;
        core.transaction.sweep_snapshotted = false;
        for index in order {
            core.carets.active = index;
            if sweep.flags & PRESERVES_VERTICAL == 0 {
                let _ = VerticalForgotten::from(&mut *core);
            }
            let (changed, yank) = (sweep.op)(core);
            outcome.text_changed |= changed;
            if yank.is_some() {
                outcome.yank = yank;
            }
        }
        core.transaction.in_sweep = false;
        core.transaction.sweep_snapshotted = false;
        core.carets.active = was_active.min(core.carets.selections.len().saturating_sub(1));
        let _ = OverlappingCaretsMerged::from(&mut *core);
        outcome.sel_changed = core.carets.selections != before;
        outcome.mode_changed = core.mode.value != before_mode;
        outcome.dirty_changed = core.revision.dirty != before_dirty;
        outcome
    }
}

impl<F> Command for ApplyDocumentEdit<F>
where
    F: FnMut(&mut EditCoreItem<'_, '_>) -> (bool, Option<RegisterValue>) + Send + 'static,
{
    type Out = ();

    fn apply(mut self, world: &mut World) {
        let result = {
            let mut state = SystemState::<(
                Query<(
                    EditCore,
                    Option<&mut VimKeymap>,
                    Option<&super::FileViewport>,
                    Has<CheckoutPreview>,
                )>,
                Query<&RepoInfoCache>,
                TabHierarchy,
                Query<CheckoutTab>,
                Query<&ClipboardHandle>,
            )>::new(world);
            let Ok((mut documents, info, hierarchy, tabs, clipboard)) = state.get_mut(world) else {
                return;
            };
            let Ok((mut core, mut parser, viewport, preview)) = documents.get_mut(self.entity)
            else {
                return;
            };
            let core = &mut core;
            if self.document.is_some_and(|id| core.revision.identity != id) {
                return;
            }
            if self.flags & PREVIEW_ALLOWED == 0
                && ReadOnlyPreview::from((
                    preview,
                    self.entity,
                    core.buffer.path.as_path(),
                    info.single().ok(),
                    &hierarchy,
                    &tabs,
                ))
                .0
            {
                return;
            }
            if let Some(viewport) = viewport {
                core.viewport.rows = viewport.rows;
                core.viewport.top_row = viewport.top_row;
            }
            if self.flags & CLIPBOARD_REGISTER != 0
                && clipboard.iter().next().is_some_and(|handle| handle.0)
                && let Some(text) = Clipboard::read_text()
                && text != core.registers.clipboard_shadow
            {
                core.registers.clipboard_shadow.clone_from(&text);
                core.registers
                    .slots
                    .insert(Registers::UNNAMED, RegisterValue::from(text));
            }
            let accepted_text = self.accepted_text.as_deref();
            if let Some(text) = accepted_text
                && (text.is_empty()
                    || !matches!(core.mode.value, EditMode::Insert | EditMode::Replace))
            {
                return;
            }
            let outcome = EditOutcome::from(CaretSweep {
                core,
                flags: self.flags,
                op: &mut self.op,
            });
            let mut trigger_wiki = false;
            if outcome.text_changed
                && let Some(text) = accepted_text
                && let Some(parser) = parser.as_mut()
            {
                let _ = AcceptedTextRecorded::from((&mut **parser, text));
                trigger_wiki = true;
            }
            let cursor_changed =
                outcome.sel_changed || outcome.mode_changed || self.flags & RENDER_CURSOR != 0;
            (
                trigger_wiki,
                Edited {
                    entity: self.entity,
                    cursor_changed,
                    document: core.revision.identity,
                    outcome,
                },
            )
        };
        if result.0 {
            world.trigger(super::WikiCompletionRequest::from(self.entity));
        }
        if self.flags & CLOSE_FIND != 0 {
            world.trigger(super::FileFindCloseRequest::from(self.entity));
        }
        world.trigger(result.1);
    }
}
