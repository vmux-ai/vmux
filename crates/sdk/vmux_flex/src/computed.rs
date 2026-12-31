use bevy_ecs::prelude::*;
use bevy_math::Vec2;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Insets {
    pub min: Vec2,
    pub max: Vec2,
}

#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct ComputedNode {
    pub size: Vec2,
    pub center: Vec2,
    pub padding: Insets,
    pub inverse_scale_factor: f32,
}

impl Default for ComputedNode {
    fn default() -> Self {
        Self {
            size: Vec2::ZERO,
            center: Vec2::ZERO,
            padding: Insets::default(),
            inverse_scale_factor: 1.0,
        }
    }
}

impl From<Vec2> for ComputedNode {
    fn from(size: Vec2) -> Self {
        Self {
            size,
            center: size * 0.5,
            ..Self::default()
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LogicalComputedNode(pub ComputedNode);

impl From<ComputedNode> for LogicalComputedNode {
    fn from(node: ComputedNode) -> Self {
        let inverse_scale = node.inverse_scale_factor.max(1.0e-6);
        Self(ComputedNode {
            size: node.size * inverse_scale,
            center: node.center * inverse_scale,
            padding: Insets {
                min: node.padding.min * inverse_scale,
                max: node.padding.max * inverse_scale,
            },
            inverse_scale_factor: 1.0,
        })
    }
}

impl From<&ComputedNode> for LogicalComputedNode {
    fn from(node: &ComputedNode) -> Self {
        Self::from(*node)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NodeRect {
    pub size: Vec2,
    pub center: Vec2,
    pub padding: Insets,
    pub inverse_scale_factor: f32,
    pub min: Vec2,
    pub max: Vec2,
    pub is_empty: bool,
    pub scale: f32,
    pub padding_box: Vec2,
}

impl From<ComputedNode> for NodeRect {
    fn from(node: ComputedNode) -> Self {
        let half = node.size * 0.5;
        let is_empty = !(node.size.x > 0.0
            && node.size.y > 0.0
            && node.size.x.is_finite()
            && node.size.y.is_finite());
        Self {
            size: node.size,
            center: node.center,
            padding: node.padding,
            inverse_scale_factor: node.inverse_scale_factor,
            min: node.center - half,
            max: node.center + half,
            is_empty,
            scale: 1.0 / node.inverse_scale_factor.max(1.0e-6),
            padding_box: node.size + node.padding.min + node.padding.max,
        }
    }
}

impl From<&ComputedNode> for NodeRect {
    fn from(node: &ComputedNode) -> Self {
        Self::from(*node)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NodeRectPoint(pub NodeRect, pub Vec2);

impl From<NodeRectPoint> for bool {
    fn from(NodeRectPoint(rect, point): NodeRectPoint) -> Self {
        point.x >= rect.min.x
            && point.x <= rect.max.x
            && point.y >= rect.min.y
            && point.y <= rect.max.y
    }
}

impl From<NodeRectPoint> for Option<Vec2> {
    fn from(NodeRectPoint(rect, point): NodeRectPoint) -> Self {
        if !bool::from(NodeRectPoint(rect, point)) {
            return None;
        }
        Some((point - rect.min) / rect.scale)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl ComputedNode {
        fn at(center: Vec2, size: Vec2) -> Self {
            Self {
                size,
                center,
                ..Default::default()
            }
        }
    }

    #[test]
    fn corners_sit_half_a_size_either_side_of_the_centre() {
        let rect = NodeRect::from(ComputedNode::at(
            Vec2::new(400.0, 300.0),
            Vec2::new(200.0, 100.0),
        ));

        assert_eq!(rect.min, Vec2::new(300.0, 250.0));
        assert_eq!(rect.max, Vec2::new(500.0, 350.0));
    }

    #[test]
    fn edges_and_corners_count_as_inside() {
        let rect = NodeRect::from(ComputedNode::at(
            Vec2::new(100.0, 100.0),
            Vec2::new(50.0, 50.0),
        ));

        assert!(bool::from(NodeRectPoint(rect, Vec2::new(75.0, 75.0))));
        assert!(bool::from(NodeRectPoint(rect, Vec2::new(125.0, 125.0))));
        assert!(!bool::from(NodeRectPoint(rect, Vec2::new(74.9, 100.0))));
    }

    #[test]
    fn halving_a_retina_rect_gives_the_logical_one() {
        let rect = ComputedNode {
            inverse_scale_factor: 0.5,
            ..ComputedNode::at(Vec2::new(788.0, 84.0), Vec2::new(1544.0, 168.0))
        };

        let logical = LogicalComputedNode::from(rect).0;
        let logical_rect = NodeRect::from(logical);

        assert_eq!(logical.size, Vec2::new(772.0, 84.0));
        assert_eq!(logical_rect.min, Vec2::new(8.0, 0.0));
        assert_eq!(logical_rect.scale, 1.0);
    }

    #[test]
    fn a_window_point_becomes_logical_pixels_from_the_rects_own_corner() {
        let rect = NodeRect::from(ComputedNode {
            inverse_scale_factor: 0.5,
            ..ComputedNode::at(Vec2::new(300.0, 200.0), Vec2::new(400.0, 300.0))
        });

        assert_eq!(rect.min, Vec2::new(100.0, 50.0));
        assert_eq!(
            Option::<Vec2>::from(NodeRectPoint(rect, Vec2::new(300.0, 250.0))),
            Some(Vec2::splat(100.0))
        );
        assert_eq!(
            Option::<Vec2>::from(NodeRectPoint(rect, Vec2::new(99.0, 250.0))),
            None
        );
    }

    #[test]
    fn the_padding_box_adds_both_insets() {
        let rect = NodeRect::from(ComputedNode {
            padding: Insets {
                min: Vec2::new(4.0, 8.0),
                max: Vec2::new(6.0, 2.0),
            },
            ..ComputedNode::at(Vec2::ZERO, Vec2::new(100.0, 50.0))
        });

        assert_eq!(rect.padding_box, Vec2::new(110.0, 60.0));
    }

    #[test]
    fn an_unscaled_rect_survives_conversion_to_logical() {
        let rect = ComputedNode::from(Vec2::new(400.0, 300.0));
        let node_rect = NodeRect::from(rect);

        assert_eq!(node_rect.scale, 1.0);
        assert_eq!(LogicalComputedNode::from(rect).0, rect);
        assert_eq!(node_rect.min, Vec2::ZERO);
    }

    #[test]
    fn a_rect_with_no_area_or_a_broken_one_is_empty() {
        assert!(NodeRect::from(ComputedNode::at(Vec2::ZERO, Vec2::new(0.0, 10.0))).is_empty);
        assert!(NodeRect::from(ComputedNode::at(Vec2::ZERO, Vec2::new(f32::NAN, 10.0))).is_empty);
        assert!(!NodeRect::from(ComputedNode::at(Vec2::ZERO, Vec2::new(1.0, 1.0))).is_empty);
    }
}
