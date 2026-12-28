use bevy_ecs::entity::EntityHashMap;
use bevy_ecs::prelude::*;
use bevy_math::Vec2;
use taffy::TaffyTree;

#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct LayoutContext {
    pub scale_factor: f32,
    pub physical_size: Vec2,
}

pub(crate) struct TaffyCell(pub(crate) TaffyTree<()>);

#[expect(
    unsafe_code,
    reason = "TaffyTree is Send as long as the calc feature is off"
)]
unsafe impl Send for TaffyCell {}

#[expect(
    unsafe_code,
    reason = "TaffyTree is Sync as long as the calc feature is off"
)]
unsafe impl Sync for TaffyCell {}

#[derive(Clone, Copy)]
pub(crate) struct FlexNode {
    pub(crate) id: taffy::NodeId,
    pub(crate) viewport: Option<taffy::NodeId>,
}

#[derive(Component, Default)]
pub struct Tree {
    pub(crate) taffy: TaffyCell,
    pub(crate) entities: EntityHashMap<FlexNode>,
    pub(crate) contexts: EntityHashMap<LayoutContext>,
    pub(crate) active_roots: Vec<(Entity, LayoutContext, bool)>,
}

impl Default for TaffyCell {
    fn default() -> Self {
        Self(TaffyTree::new())
    }
}
