use bevy_ecs::prelude::*;
use bevy_transform::components::Transform;
use vmux_flex::{AlignItems, JustifyContent, Node, Val};

pub use vmux_contract::pane::{
    PaneSplitApplied, PaneSplitBundle, PaneSplitGaps, PaneSplitGapsApplied, PaneSplitNode,
};

use crate::{Pane, PaneSize};

#[derive(Bundle)]
pub struct PaneBundle {
    pub pane: Pane,
    pub size: PaneSize,
    pub transform: Transform,
    pub node: Node,
}

impl Default for PaneBundle {
    fn default() -> Self {
        Self {
            pane: Pane,
            size: PaneSize::default(),
            transform: Transform::default(),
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
