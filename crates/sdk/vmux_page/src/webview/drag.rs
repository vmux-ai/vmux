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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClippedDragRegion {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
    pub bounds_min: Vec2,
    pub bounds_max: Vec2,
    pub scale: f32,
}

impl From<ClippedDragRegion> for Option<WindowDragRegion> {
    fn from(input: ClippedDragRegion) -> Self {
        if !input.left.is_finite()
            || !input.top.is_finite()
            || !input.width.is_finite()
            || !input.height.is_finite()
            || !input.scale.is_finite()
            || input.scale <= 0.0
            || input.bounds_max.x <= input.bounds_min.x
            || input.bounds_max.y <= input.bounds_min.y
        {
            return None;
        }
        let left_px = input.left * input.scale;
        let top_px = input.top * input.scale;
        let region = WindowDragRegion {
            left_px: left_px.max(input.bounds_min.x),
            top_px: top_px.max(input.bounds_min.y),
            right_px: (left_px + input.width * input.scale).min(input.bounds_max.x),
            bottom_px: (top_px + input.height * input.scale).min(input.bounds_max.y),
        };
        if region.right_px <= region.left_px || region.bottom_px <= region.top_px {
            return None;
        }
        Some(region)
    }
}

pub struct DragRegionHit(pub WindowDragRegion, pub f32, pub f32);

impl From<DragRegionHit> for bool {
    fn from(DragRegionHit(region, x_px, y_px): DragRegionHit) -> Self {
        x_px >= region.left_px
            && x_px <= region.right_px
            && y_px >= region.top_px
            && y_px <= region.bottom_px
    }
}

pub struct DragPointQuery<'a>(
    pub &'a PublishedWindowDragRegions,
    pub Entity,
    pub f32,
    pub f32,
);

impl From<DragPointQuery<'_>> for bool {
    fn from(DragPointQuery(regions, window, x_px, y_px): DragPointQuery<'_>) -> Self {
        regions.allowed.iter().any(|(owner, region)| {
            *owner == window && bool::from(DragRegionHit(*region, x_px, y_px))
        }) && !regions.blocked.iter().any(|(owner, region)| {
            *owner == window && bool::from(DragRegionHit(*region, x_px, y_px))
        })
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

        assert!(bool::from(DragPointQuery(&regions, window, 50.0, 20.0)));
        assert!(!bool::from(DragPointQuery(&regions, window, 200.0, 20.0)));
        assert!(bool::from(DragPointQuery(&regions, window, 400.0, 20.0)));
    }

    #[test]
    fn clipped_region_scales_and_clips_to_bounds() {
        let region = Option::<WindowDragRegion>::from(ClippedDragRegion {
            left: 300.0,
            top: 8.0,
            width: 400.0,
            height: 40.0,
            bounds_min: Vec2::new(16.0, 16.0),
            bounds_max: Vec2::new(2016.0, 184.0),
            scale: 2.0,
        })
        .expect("region");
        assert_eq!(region.left_px, 600.0);
        assert_eq!(region.top_px, 16.0);
        assert_eq!(region.right_px, 1400.0);
        assert_eq!(region.bottom_px, 96.0);
        assert_eq!(
            Option::<WindowDragRegion>::from(ClippedDragRegion {
                left: 400.0,
                top: 0.0,
                width: 100.0,
                height: 40.0,
                bounds_min: Vec2::ZERO,
                bounds_max: Vec2::new(200.0, 84.0),
                scale: 1.0,
            }),
            None
        );
    }
}
