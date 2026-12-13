use bevy_ecs::prelude::*;

use super::Intent;
use crate::edit::core::EditCoreItem;
use crate::edit::ex::ExRange;
use crate::edit::{EditMode, Motion};

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct MoveRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) motion: Motion,
}

impl Intent for MoveRequest {
    fn preserves_vertical(&self) -> bool {
        matches!(
            self.motion,
            Motion::Up | Motion::Down | Motion::PageUp | Motion::PageDown
        )
    }
    const PER_CARET: bool = true;
    const PREVIEW_ALLOWED: bool = true;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        core.move_caret(self.motion)
    }
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct SelectRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) motion: Motion,
}

impl Intent for SelectRequest {
    fn preserves_vertical(&self) -> bool {
        matches!(
            self.motion,
            Motion::Up | Motion::Down | Motion::PageUp | Motion::PageDown
        )
    }
    const PER_CARET: bool = true;
    const PREVIEW_ALLOWED: bool = true;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        core.select_caret(self.motion)
    }
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct ModeRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) mode: EditMode,
}

impl Intent for ModeRequest {
    const PER_CARET: bool = false;
    const PREVIEW_ALLOWED: bool = true;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        core.set_mode(self.mode)
    }
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct UndoRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
}

impl Intent for UndoRequest {
    const PER_CARET: bool = false;
    const PREVIEW_ALLOWED: bool = false;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        core.undo()
    }
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct RedoRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
}

impl Intent for RedoRequest {
    const PER_CARET: bool = false;
    const PREVIEW_ALLOWED: bool = false;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        core.redo()
    }
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct UndoTimeRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) forward: bool,
    pub(in crate::host::editing) count: usize,
}

impl Intent for UndoTimeRequest {
    const PER_CARET: bool = false;
    const PREVIEW_ALLOWED: bool = false;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        core.undo_time(self.forward, self.count)
    }
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct SearchRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) pattern: String,
    pub(in crate::host::editing) forward: bool,
}

impl Intent for SearchRequest {
    const RENDER_CURSOR: bool = true;
    const PER_CARET: bool = false;
    const PREVIEW_ALLOWED: bool = true;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        core.set_search(self.pattern.clone(), self.forward)
    }
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct SearchWordRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) forward: bool,
}

impl Intent for SearchWordRequest {
    const RENDER_CURSOR: bool = true;
    const PER_CARET: bool = false;
    const PREVIEW_ALLOWED: bool = true;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        core.search_word(self.forward)
    }
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct ClearSearchHighlightRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
}

impl Intent for ClearSearchHighlightRequest {
    const CLOSE_FIND: bool = true;
    const RENDER_CURSOR: bool = true;
    const PER_CARET: bool = false;
    const PREVIEW_ALLOWED: bool = true;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        core.clear_search()
    }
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

impl Intent for SubstituteRequest {
    const PER_CARET: bool = false;
    const PREVIEW_ALLOWED: bool = false;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        core.substitution(
            self.range,
            self.pattern.clone(),
            self.replacement.clone(),
            self.all,
        )
    }
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct DeleteLinesRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) range: ExRange,
}

impl Intent for DeleteLinesRequest {
    const PER_CARET: bool = false;
    const PREVIEW_ALLOWED: bool = false;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        core.delete_lines(self.range)
    }
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct YankLinesRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) range: ExRange,
}

impl Intent for YankLinesRequest {
    const PER_CARET: bool = false;
    const PREVIEW_ALLOWED: bool = true;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        core.yank_lines(self.range)
    }
}
