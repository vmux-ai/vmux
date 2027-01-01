#[cfg(feature = "screenshots")]
use std::sync::Arc;

use bevy_ecs::prelude::Entity;

pub mod demo;
#[cfg(any(feature = "screenshots", feature = "recording"))]
pub(crate) mod platform;
#[cfg(feature = "recording")]
pub mod recording;
#[cfg(feature = "screenshots")]
pub mod screenshots;
#[cfg(feature = "recording")]
mod storage;
pub mod studio;

#[cfg(feature = "screenshots")]
pub(crate) type WakeFn = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

impl From<(u32, u32)> for Size {
    fn from((width, height): (u32, u32)) -> Self {
        Self { width, height }
    }
}

impl From<(Size, u32)> for Size {
    fn from((size, max_edge): (Size, u32)) -> Self {
        let long = size.width.max(size.height);
        if long == 0 {
            return Self {
                width: 1,
                height: 1,
            };
        }
        if long <= max_edge {
            return Self {
                width: size.width.max(1),
                height: size.height.max(1),
            };
        }
        let scale = max_edge as f64 / long as f64;
        Self {
            width: ((size.width as f64 * scale).round() as u32).max(1),
            height: ((size.height as f64 * scale).round() as u32).max(1),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CropRect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl From<(f32, f32, f32, f32, Size)> for CropRect {
    fn from((left, top, width, height, image): (f32, f32, f32, f32, Size)) -> Self {
        let x = (left.round().max(0.0) as u32).min(image.width.saturating_sub(1));
        let y = (top.round().max(0.0) as u32).min(image.height.saturating_sub(1));
        let w = (width.round().max(1.0) as u32).min(image.width - x);
        let h = (height.round().max(1.0) as u32).min(image.height - y);
        Self { x, y, w, h }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    pub window: Entity,
    pub size: Size,
    pub scale: f64,
    pub crop: Option<CropRect>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downscale_caps_long_edge_without_upscaling() {
        assert_eq!(
            Size::from((Size::from((800, 600)), 800)),
            Size::from((800, 600))
        );
        assert_eq!(
            Size::from((Size::from((1600, 800)), 800)),
            Size::from((800, 400))
        );
        assert_eq!(Size::from((Size::from((0, 0)), 800)), Size::from((1, 1)));
    }

    #[test]
    fn crop_rect_clamps_to_image() {
        let rect = CropRect::from((60.0, 70.0, 80.0, 60.0, Size::from((1000, 1000))));
        assert_eq!(
            rect,
            CropRect {
                x: 60,
                y: 70,
                w: 80,
                h: 60,
            }
        );

        let rect = CropRect::from((970.0, 970.0, 40.0, 40.0, Size::from((1000, 1000))));
        assert_eq!(
            rect,
            CropRect {
                x: 970,
                y: 970,
                w: 30,
                h: 30,
            }
        );
    }
}
