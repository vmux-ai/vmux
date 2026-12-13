use crate::edit::EditMode;
use bevy_ecs::prelude::*;

use super::Intent;
use crate::edit::core::EditCoreItem;

#[derive(EntityEvent, Clone)]
pub(crate) struct ReshapeRequest {
    #[event_target]
    pub(crate) entity: Entity,
    pub(crate) document: Option<uuid::Uuid>,
    pub(crate) shape: crate::shape::BufferShape,
}

impl Intent for ReshapeRequest {
    const PER_CARET: bool = false;
    const PREVIEW_ALLOWED: bool = false;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        core.reshape_document(self.shape)
    }
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct MarkRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) name: char,
}

impl Intent for MarkRequest {
    const PER_CARET: bool = false;
    const PREVIEW_ALLOWED: bool = true;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        core.set_mark(self.name)
    }
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct GotoMarkRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) name: char,
    pub(in crate::host::editing) linewise: bool,
}

impl Intent for GotoMarkRequest {
    const PER_CARET: bool = false;
    const PREVIEW_ALLOWED: bool = true;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        core.goto_mark(self.name, self.linewise)
    }
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct JumpRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) back: bool,
    pub(in crate::host::editing) count: usize,
}

impl Intent for JumpRequest {
    const PER_CARET: bool = false;
    const PREVIEW_ALLOWED: bool = true;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        core.jump_list(self.back, self.count)
    }
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct ChangeRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) back: bool,
    pub(in crate::host::editing) count: usize,
}

impl Intent for ChangeRequest {
    const PER_CARET: bool = false;
    const PREVIEW_ALLOWED: bool = true;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        core.change_list(self.back, self.count)
    }
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct BeginBlockInsertRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) after: bool,
}

impl Intent for BeginBlockInsertRequest {
    const PER_CARET: bool = false;
    const PREVIEW_ALLOWED: bool = false;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        core.begin_block(self.after)
    }
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct FinishBlockInsertRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) text: String,
}

impl Intent for FinishBlockInsertRequest {
    const PER_CARET: bool = false;
    const PREVIEW_ALLOWED: bool = false;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        core.finish_block(self.text.clone())
    }
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct IncrementRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) delta: i64,
}

impl Intent for IncrementRequest {
    const PER_CARET: bool = false;
    const PREVIEW_ALLOWED: bool = false;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        core.increment(self.delta)
    }
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct SwapSelectionRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
}

impl Intent for SwapSelectionRequest {
    const PER_CARET: bool = true;
    const PREVIEW_ALLOWED: bool = true;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        core.swap_selection()
    }
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct SelectObjectRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) object: crate::edit::TextObject,
}

impl Intent for SelectObjectRequest {
    const PER_CARET: bool = true;
    const PREVIEW_ALLOWED: bool = true;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        core.select_object(self.object)
    }
}

#[derive(EntityEvent, Clone)]
pub(crate) struct SelectOccurrencesRequest {
    #[event_target]
    pub(crate) entity: Entity,
    pub(crate) document: Option<uuid::Uuid>,
}

impl Intent for SelectOccurrencesRequest {
    const PER_CARET: bool = false;
    const PREVIEW_ALLOWED: bool = true;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        core.select_occurrences()
    }
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct CollapseCaretsRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
}

impl Intent for CollapseCaretsRequest {
    const PER_CARET: bool = false;
    const PREVIEW_ALLOWED: bool = true;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        core.collapse()
    }
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct AddCaretRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) direction: crate::edit::command::VerticalDirection,
}

impl Intent for AddCaretRequest {
    const PER_CARET: bool = false;
    const PREVIEW_ALLOWED: bool = true;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        core.add_caret(self.direction)
    }
}

#[derive(EntityEvent)]
pub(in crate::host::editing) struct PasteTextRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) text: String,
}

impl Intent for PasteTextRequest {
    const PER_CARET: bool = true;
    const PREVIEW_ALLOWED: bool = false;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        (core.paste(&self.text), None)
    }
}

#[derive(EntityEvent)]
pub(in crate::host::editing) struct CommittedTextRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) text: String,
}

impl Intent for CommittedTextRequest {
    const PER_CARET: bool = true;
    const PREVIEW_ALLOWED: bool = false;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn accepted_text(&self) -> Option<&str> {
        Some(&self.text)
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        if core.mode.value == EditMode::Replace {
            core.overtype(self.text.clone())
        } else {
            core.insert(self.text.clone())
        }
    }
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

impl Intent for CompletionInsertRequest {
    const PER_CARET: bool = false;
    const PREVIEW_ALLOWED: bool = false;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        let start = crate::host::edit::buffer::TextBufferOps(&core.buffer)
            .coords_to_char(self.line as usize, self.replace_from_col as usize);
        let head = core.primary().head;
        core.carets.selections = vec![crate::edit::Selection {
            anchor: start.min(head),
            head: start.max(head),
        }];
        core.insert(self.text.clone())
    }
}
