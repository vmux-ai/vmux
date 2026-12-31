use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryFilter;
use bevy_reflect::Reflect;
#[cfg(feature = "contracts")]
use vmux_api::open_target::PaneDirection;
#[cfg(feature = "geometry")]
use vmux_flex::{AlignItems, Direction, Node, Val, Visibility};

pub const PANE_GAP_PX: f32 = 4.0;

#[derive(Component, Reflect, Default)]
#[reflect(Component)]
#[type_path = "vmux_desktop::layout::pane"]
pub struct Pane;

#[derive(QueryFilter)]
pub struct LeafPane {
    _pane: With<Pane>,
    _not_split: Without<PaneSplit>,
}

#[derive(Component, Reflect, Default, Clone, Debug, PartialEq, Eq, Hash)]
#[reflect(Component)]
#[type_path = "vmux_desktop::layout::pane"]
pub struct PaneId(pub String);

#[derive(Component, Reflect, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[reflect(Component)]
#[type_path = "vmux_desktop::layout::pane"]
pub struct SpawnSeq(pub u64);

#[derive(Component, Reflect)]
#[reflect(Component)]
#[type_path = "vmux_desktop::layout::pane"]
pub struct PaneSplit {
    pub direction: PaneSplitDirection,
}

#[derive(Reflect, Clone, Copy, PartialEq, Eq, Default, Debug)]
#[type_path = "vmux_desktop::layout::pane"]
pub enum PaneSplitDirection {
    #[default]
    Row,
    Column,
}

#[derive(Component, Reflect, Clone, Copy, Debug)]
#[reflect(Component)]
#[type_path = "vmux_desktop::layout::pane"]
pub struct PaneSize {
    pub flex_grow: f32,
}

impl Default for PaneSize {
    fn default() -> Self {
        Self { flex_grow: 1.0 }
    }
}

#[cfg(feature = "contracts")]
impl From<PaneDirection> for PaneSplitDirection {
    fn from(direction: PaneDirection) -> Self {
        match direction {
            PaneDirection::Left | PaneDirection::Right => Self::Row,
            PaneDirection::Top | PaneDirection::Bottom => Self::Column,
        }
    }
}

#[cfg(feature = "geometry")]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaneSplitGaps {
    pub column_gap: Val,
    pub row_gap: Val,
}

#[cfg(feature = "geometry")]
#[derive(Bundle)]
pub struct PaneSplitBundle {
    pub pane: Pane,
    pub split: PaneSplit,
    pub size: PaneSize,
    pub visibility: Visibility,
    pub node: Node,
}

#[cfg(feature = "geometry")]
impl From<PaneSplitDirection> for PaneSplitBundle {
    fn from(direction: PaneSplitDirection) -> Self {
        Self {
            pane: Pane,
            split: PaneSplit { direction },
            size: PaneSize::default(),
            visibility: Visibility::default(),
            node: PaneSplitNode::from((direction, 1.0, PANE_GAP_PX)).0,
        }
    }
}

#[cfg(feature = "geometry")]
impl From<PaneSplitDirection> for Direction {
    fn from(direction: PaneSplitDirection) -> Self {
        match direction {
            PaneSplitDirection::Row => Direction::Row,
            PaneSplitDirection::Column => Direction::Column,
        }
    }
}

#[cfg(feature = "geometry")]
impl From<(PaneSplitDirection, f32)> for PaneSplitGaps {
    fn from((direction, gap): (PaneSplitDirection, f32)) -> Self {
        match direction {
            PaneSplitDirection::Row => PaneSplitGaps {
                column_gap: Val::Px(gap),
                row_gap: Val::Px(0.0),
            },
            PaneSplitDirection::Column => PaneSplitGaps {
                column_gap: Val::Px(0.0),
                row_gap: Val::Px(gap),
            },
        }
    }
}

#[cfg(feature = "geometry")]
pub struct PaneSplitNode(pub Node);

#[cfg(feature = "geometry")]
impl From<(PaneSplitDirection, f32, f32)> for PaneSplitNode {
    fn from((direction, flex_grow, gap_px): (PaneSplitDirection, f32, f32)) -> Self {
        let gaps = PaneSplitGaps::from((direction, gap_px));
        Self(Node {
            flex_grow,
            flex_basis: Val::Px(0.0),
            flex_direction: Direction::from(direction),
            column_gap: gaps.column_gap,
            row_gap: gaps.row_gap,
            align_items: AlignItems::Stretch,
            ..Default::default()
        })
    }
}

#[cfg(feature = "geometry")]
pub struct PaneSplitGapsApplied;

#[cfg(feature = "geometry")]
impl From<(PaneSplitDirection, &mut Node, f32)> for PaneSplitGapsApplied {
    fn from((direction, node, gap): (PaneSplitDirection, &mut Node, f32)) -> Self {
        let gaps = PaneSplitGaps::from((direction, gap));
        node.column_gap = gaps.column_gap;
        node.row_gap = gaps.row_gap;
        Self
    }
}

#[cfg(feature = "geometry")]
pub struct PaneSplitApplied;

#[cfg(feature = "geometry")]
impl From<(PaneSplitDirection, &mut Node, f32)> for PaneSplitApplied {
    fn from((direction, node, gap): (PaneSplitDirection, &mut Node, f32)) -> Self {
        node.flex_basis = Val::Px(0.0);
        node.flex_direction = Direction::from(direction);
        let _ = PaneSplitGapsApplied::from((direction, node, gap));
        Self
    }
}
