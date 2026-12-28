use bevy_ecs::prelude::*;
use bevy_reflect::Reflect;
use vmux_api::open_target::PaneDirection;
use vmux_flex::{AlignItems, JustifyContent, Node, Val};

pub use crate::pane::{
    LeafPane, PANE_GAP_PX, Pane, PaneId, PaneSize, PaneSplit, PaneSplitApplied, PaneSplitBundle,
    PaneSplitDirection, PaneSplitGaps, PaneSplitGapsApplied, PaneSplitNode, SpawnSeq,
};

#[derive(Bundle)]
pub struct PaneBundle {
    pub pane: Pane,
    pub size: PaneSize,
    pub node: Node,
}

impl Default for PaneBundle {
    fn default() -> Self {
        Self {
            pane: Pane,
            size: PaneSize::default(),
            node: Node {
                flex_grow: 1.0,
                flex_basis: Val::Px(0.0),
                align_items: AlignItems::Stretch,
                justify_content: JustifyContent::Stretch,
                ..Default::default()
            },
        }
    }
}

#[derive(Component, Default)]
pub struct SpawnCounter(pub u64);

#[derive(Component, Reflect, Default, Clone, Copy, Debug, PartialEq, Eq)]
#[component(storage = "SparseSet")]
#[reflect(Component)]
#[type_path = "vmux_desktop::layout::pane"]
pub struct SynchronizePanes;

#[derive(Message, Clone)]
pub struct OpenBesideRequest {
    pub pane: Entity,
    pub direction: Option<PaneDirection>,
    pub url: String,
    pub request_id: Option<[u8; 16]>,
    pub focus: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SiblingDirection {
    Previous,
    Next,
}

#[vmux_ecs::system_set]
pub struct PlacementAdmissionSet;

#[vmux_ecs::system_set]
pub struct PlacementCommitSet;

#[derive(EntityEvent, Clone)]
pub struct PlaceStackRequest {
    #[event_target]
    pub operation: Entity,
    pub stack: Entity,
    pub anchor: Entity,
    pub url: String,
    pub direction: Option<PaneDirection>,
    pub automatic: bool,
    pub primary_anchor: bool,
    pub focus: bool,
}

#[derive(EntityEvent)]
pub struct StackPlaced {
    #[event_target]
    pub operation: Entity,
    pub stack: Entity,
    pub result: Result<Entity, String>,
}

#[derive(EntityEvent)]
pub struct PlacementStarting {
    #[event_target]
    pub operation: Entity,
}
