use bevy_ecs::prelude::*;

use crate::rope::Rope;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DisplayMapSet {
    Command,
    Reconcile,
}

#[derive(Component, Clone, Debug, Default)]
#[require(SoftWrapConfig, DisplayProjection)]
pub struct DisplayMapBuffer {
    pub rope: Rope,
    pub revision: u64,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SoftWrapConfig {
    pub max_columns: Option<u32>,
    pub tab_width: u16,
}

impl Default for SoftWrapConfig {
    fn default() -> Self {
        Self {
            max_columns: None,
            tab_width: 4,
        }
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct FoldSpan {
    pub start_line: u32,
    pub end_line: u32,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[component(storage = "SparseSet")]
pub struct FoldCollapsed;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum InlineBlockKind {
    DiffHunk,
    Diagnostic,
    Suggestion,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum InlineBlockPlacement {
    Above,
    #[default]
    Below,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct InlineBlock {
    pub anchor_line: u32,
    pub height_rows: u32,
    pub kind: InlineBlockKind,
    pub placement: InlineBlockPlacement,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayRow {
    Text {
        buffer_line: u32,
        start_col: u32,
        end_col: u32,
        folded_after: Option<u32>,
    },
    InlineBlock {
        block: Entity,
        anchor_line: u32,
        kind: InlineBlockKind,
        row_in_block: u32,
    },
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct DisplayProjection {
    pub rows: Vec<DisplayRow>,
    pub line_to_first_row: Vec<u32>,
    pub total_rows: u32,
    pub projected_revision: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BufferPoint {
    pub line: u32,
    pub col: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DisplayPoint {
    pub row: u32,
    pub col: u32,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToggleFoldRequest {
    pub fold: Entity,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SetSoftWrapRequest {
    pub buffer: Entity,
    pub config: SoftWrapConfig,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayProjectionUpdated {
    pub buffer: Entity,
    pub total_rows: u32,
    pub revision: u64,
}
