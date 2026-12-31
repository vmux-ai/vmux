use bevy_ecs::prelude::*;
use taffy::style_helpers;

pub use computed::{ComputedNode, Insets, LogicalComputedNode, NodeRect, NodeRectPoint};
pub use node::{AlignItems, Direction, Display, JustifyContent, Node, PositionType, UiRect, Val};
pub use tree::{LayoutContext, Tree};
pub use visibility::Visibility;
#[cfg(feature = "window")]
pub use window::WindowViewportPlugin;
pub use write::FlexPlugin;

pub mod computed;
pub mod node;
#[cfg(test)]
mod tests;
pub mod tree;
pub mod visibility;
#[cfg(feature = "window")]
pub mod window;
mod write;

pub mod prelude {
    #[cfg(feature = "window")]
    pub use crate::WindowViewportPlugin;
    pub use crate::{
        AlignItems, ComputedNode, Direction, Display, FlexPlugin, Insets, JustifyContent,
        LayoutContext, LayoutSystems, LogicalComputedNode, Node, NodeRect, NodeRectPoint,
        PositionType, PrimaryViewport, UiRect, Val, Viewport, Visibility,
    };
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Viewport(pub Entity);

#[derive(Component)]
pub struct PrimaryViewport;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LayoutSystems {
    Viewport,
    Layout,
    PostLayout,
}

pub(crate) struct TaffyStyle(pub(crate) taffy::Style);

impl From<(&LayoutContext, &Node)> for TaffyStyle {
    fn from((context, node): (&LayoutContext, &Node)) -> Self {
        let lpa = |value| match value {
            Val::Auto => style_helpers::auto(),
            Val::Px(px) => style_helpers::length(context.scale_factor * px),
            Val::Percent(percent) => style_helpers::percent(percent / 100.0),
        };
        let lp = |value| match value {
            Val::Auto => style_helpers::length(0.0_f32),
            Val::Px(px) => style_helpers::length(context.scale_factor * px),
            Val::Percent(percent) => style_helpers::percent(percent / 100.0),
        };
        Self(taffy::Style {
            display: match node.display {
                Display::Flex => taffy::Display::Flex,
                Display::None => taffy::Display::None,
            },
            position: match node.position_type {
                PositionType::Relative => taffy::Position::Relative,
                PositionType::Absolute => taffy::Position::Absolute,
            },
            flex_direction: match node.flex_direction {
                Direction::Row => taffy::FlexDirection::Row,
                Direction::Column => taffy::FlexDirection::Column,
            },
            align_items: match node.align_items {
                AlignItems::Default => None,
                AlignItems::Stretch => Some(taffy::AlignItems::STRETCH),
            },
            justify_content: match node.justify_content {
                JustifyContent::Default => None,
                JustifyContent::Stretch => Some(taffy::JustifyContent::STRETCH),
            },
            inset: taffy::Rect {
                left: lpa(node.left),
                right: lpa(node.right),
                top: lpa(node.top),
                bottom: lpa(node.bottom),
            },
            padding: taffy::Rect {
                left: lp(node.padding.left),
                right: lp(node.padding.right),
                top: lp(node.padding.top),
                bottom: lp(node.padding.bottom),
            },
            flex_grow: node.flex_grow,
            flex_shrink: node.flex_shrink,
            flex_basis: lpa(node.flex_basis).into(),
            size: taffy::Size {
                width: lpa(node.width).into(),
                height: lpa(node.height).into(),
            },
            min_size: taffy::Size {
                width: lpa(node.min_width),
                height: lpa(node.min_height),
            },
            gap: taffy::Size {
                width: lp(node.column_gap),
                height: lp(node.row_gap),
            },
            ..Default::default()
        })
    }
}
