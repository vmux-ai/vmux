use bevy_ecs::prelude::*;

use super::Intent;
use crate::edit::core::EditCoreItem;
use crate::edit::{Operator, Target};

#[derive(EntityEvent, Clone)]
pub(crate) struct InsertTextRequest {
    #[event_target]
    pub(crate) entity: Entity,
    pub(crate) document: Option<uuid::Uuid>,
    pub(crate) text: String,
}

impl Intent for InsertTextRequest {
    const PER_CARET: bool = true;
    const PREVIEW_ALLOWED: bool = false;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        core.insert(self.text.clone())
    }
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct OvertypeTextRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) text: String,
}

impl Intent for OvertypeTextRequest {
    const PER_CARET: bool = true;
    const PREVIEW_ALLOWED: bool = false;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        core.overtype(self.text.clone())
    }
}

#[derive(EntityEvent, Clone)]
pub(crate) struct ReplaceTextRequest {
    #[event_target]
    pub(crate) entity: Entity,
    pub(crate) document: Option<uuid::Uuid>,
    pub(crate) text: String,
}

impl Intent for ReplaceTextRequest {
    const PER_CARET: bool = false;
    const PREVIEW_ALLOWED: bool = false;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        core.replace(self.text.clone())
    }
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct InsertNewlineRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
}

impl Intent for InsertNewlineRequest {
    const PER_CARET: bool = true;
    const PREVIEW_ALLOWED: bool = false;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        core.newline()
    }
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct InsertTabRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
}

impl Intent for InsertTabRequest {
    const PER_CARET: bool = true;
    const PREVIEW_ALLOWED: bool = false;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        core.tab()
    }
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct DeleteBackRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
}

impl Intent for DeleteBackRequest {
    const PER_CARET: bool = true;
    const PREVIEW_ALLOWED: bool = false;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        core.backspace()
    }
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct DeleteForwardRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
}

impl Intent for DeleteForwardRequest {
    const PER_CARET: bool = true;
    const PREVIEW_ALLOWED: bool = false;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        core.delete_forward()
    }
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct DeleteWordBackRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
}

impl Intent for DeleteWordBackRequest {
    const PER_CARET: bool = true;
    const PREVIEW_ALLOWED: bool = false;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        core.delete_word_back()
    }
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

impl Intent for OperatorRequest {
    const PER_CARET: bool = false;
    const PREVIEW_ALLOWED: bool = false;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        core.operate(self.operator, self.target, self.register)
    }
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

impl Intent for PutRequest {
    const CLIPBOARD_REGISTER: bool = true;
    const PER_CARET: bool = false;
    const PREVIEW_ALLOWED: bool = false;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        core.put(self.before, self.count, self.register)
    }
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct ReplaceCharRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) ch: char,
    pub(in crate::host::editing) count: usize,
}

impl Intent for ReplaceCharRequest {
    const PER_CARET: bool = true;
    const PREVIEW_ALLOWED: bool = false;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        core.replace_char(self.ch, self.count)
    }
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct JoinLinesRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) count: usize,
    pub(in crate::host::editing) spaces: bool,
}

impl Intent for JoinLinesRequest {
    const PER_CARET: bool = false;
    const PREVIEW_ALLOWED: bool = false;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        core.join_lines(self.count, self.spaces)
    }
}

#[derive(EntityEvent, Clone)]
pub(in crate::host::editing) struct OpenLineRequest {
    #[event_target]
    pub(in crate::host::editing) entity: Entity,
    pub(in crate::host::editing) document: Option<uuid::Uuid>,
    pub(in crate::host::editing) above: bool,
}

impl Intent for OpenLineRequest {
    const PER_CARET: bool = false;
    const PREVIEW_ALLOWED: bool = false;
    fn document(&self) -> Option<uuid::Uuid> {
        self.document
    }
    fn applied(
        &self,
        core: &mut EditCoreItem<'_, '_>,
    ) -> (bool, Option<crate::edit::RegisterValue>) {
        core.open_line(self.above)
    }
}
