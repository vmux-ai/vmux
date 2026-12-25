use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryFilter;
use bevy_reflect::Reflect;
#[cfg(feature = "flex")]
use vmux_flex::{AlignItems, FlexDirection, Node, Val, Visibility};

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
impl From<vmux_api::open_target::PaneDirection> for PaneSplitDirection {
    fn from(direction: vmux_api::open_target::PaneDirection) -> Self {
        match direction {
            vmux_api::open_target::PaneDirection::Left
            | vmux_api::open_target::PaneDirection::Right => Self::Row,
            vmux_api::open_target::PaneDirection::Top
            | vmux_api::open_target::PaneDirection::Bottom => Self::Column,
        }
    }
}

#[cfg(feature = "flex")]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaneSplitGaps {
    pub column_gap: Val,
    pub row_gap: Val,
}

#[cfg(feature = "flex")]
impl PaneSplit {
    pub fn bundle(direction: PaneSplitDirection) -> impl Bundle {
        let split = Self { direction };
        let node = direction.split_node(1.0, PANE_GAP_PX);
        (
            Pane,
            split,
            PaneSize::default(),
            Visibility::default(),
            node,
        )
    }
}

#[cfg(feature = "flex")]
impl PaneSplitDirection {
    pub fn flex_direction(self) -> FlexDirection {
        match self {
            Self::Row => FlexDirection::Row,
            Self::Column => FlexDirection::Column,
        }
    }

    pub fn gaps(self, gap: f32) -> PaneSplitGaps {
        match self {
            Self::Row => PaneSplitGaps {
                column_gap: Val::Px(gap),
                row_gap: Val::Px(0.0),
            },
            Self::Column => PaneSplitGaps {
                column_gap: Val::Px(0.0),
                row_gap: Val::Px(gap),
            },
        }
    }

    pub fn split_node(self, flex_grow: f32, gap_px: f32) -> Node {
        let gaps = self.gaps(gap_px);
        Node {
            flex_grow,
            flex_basis: Val::Px(0.0),
            flex_direction: self.flex_direction(),
            column_gap: gaps.column_gap,
            row_gap: gaps.row_gap,
            align_items: AlignItems::Stretch,
            ..Default::default()
        }
    }

    pub fn apply_gaps(self, node: &mut Node, gap: f32) {
        let gaps = self.gaps(gap);
        node.column_gap = gaps.column_gap;
        node.row_gap = gaps.row_gap;
    }

    pub fn apply_split(self, node: &mut Node, gap: f32) {
        node.flex_basis = Val::Px(0.0);
        node.flex_direction = self.flex_direction();
        self.apply_gaps(node, gap);
    }
}
