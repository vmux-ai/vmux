use bevy_ecs::prelude::{Component, Entity};
use bevy_math::Vec2;

#[derive(Component, Clone, Default)]
pub struct PublishedWindowDragRegions {
    pub allowed: Vec<(Entity, WindowDragRegion)>,
    pub blocked: Vec<(Entity, WindowDragRegion)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowDragRegion {
    pub left_px: f32,
    pub top_px: f32,
    pub right_px: f32,
    pub bottom_px: f32,
}

impl WindowDragRegion {
    pub fn contains_point(
        regions: &PublishedWindowDragRegions,
        window: Entity,
        x_px: f32,
        y_px: f32,
    ) -> bool {
        regions
            .allowed
            .iter()
            .any(|(owner, region)| *owner == window && region.contains(x_px, y_px))
            && !regions
                .blocked
                .iter()
                .any(|(owner, region)| *owner == window && region.contains(x_px, y_px))
    }

    pub fn from_clipped(
        left: f32,
        top: f32,
        width: f32,
        height: f32,
        bounds_min: Vec2,
        bounds_max: Vec2,
        scale: f32,
    ) -> Option<Self> {
        if !left.is_finite()
            || !top.is_finite()
            || !width.is_finite()
            || !height.is_finite()
            || !scale.is_finite()
            || scale <= 0.0
            || bounds_max.x <= bounds_min.x
            || bounds_max.y <= bounds_min.y
        {
            return None;
        }
        let left_px = left * scale;
        let top_px = top * scale;
        let region = Self {
            left_px: left_px.max(bounds_min.x),
            top_px: top_px.max(bounds_min.y),
            right_px: (left_px + width * scale).min(bounds_max.x),
            bottom_px: (top_px + height * scale).min(bounds_max.y),
        };
        if region.right_px <= region.left_px || region.bottom_px <= region.top_px {
            return None;
        }
        Some(region)
    }

    pub fn contains(self, x_px: f32, y_px: f32) -> bool {
        x_px >= self.left_px
            && x_px <= self.right_px
            && y_px >= self.top_px
            && y_px <= self.bottom_px
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocked_regions_override_allowed_regions() {
        let window = Entity::PLACEHOLDER;
        let regions = PublishedWindowDragRegions {
            allowed: vec![(
                window,
                WindowDragRegion {
                    left_px: 0.0,
                    top_px: 0.0,
                    right_px: 500.0,
                    bottom_px: 40.0,
                },
            )],
            blocked: vec![(
                window,
                WindowDragRegion {
                    left_px: 100.0,
                    top_px: 0.0,
                    right_px: 300.0,
                    bottom_px: 40.0,
                },
            )],
        };

        assert!(WindowDragRegion::contains_point(
            &regions, window, 50.0, 20.0
        ));
        assert!(!WindowDragRegion::contains_point(
            &regions, window, 200.0, 20.0
        ));
        assert!(WindowDragRegion::contains_point(
            &regions, window, 400.0, 20.0
        ));
    }

    #[test]
    fn clipped_region_scales_and_clips_to_bounds() {
        let region = WindowDragRegion::from_clipped(
            300.0,
            8.0,
            400.0,
            40.0,
            Vec2::new(16.0, 16.0),
            Vec2::new(2016.0, 184.0),
            2.0,
        )
        .expect("region");
        assert_eq!(region.left_px, 600.0);
        assert_eq!(region.top_px, 16.0);
        assert_eq!(region.right_px, 1400.0);
        assert_eq!(region.bottom_px, 96.0);
        assert_eq!(
            WindowDragRegion::from_clipped(
                400.0,
                0.0,
                100.0,
                40.0,
                Vec2::ZERO,
                Vec2::new(200.0, 84.0),
                1.0,
            ),
            None
        );
    }
}
