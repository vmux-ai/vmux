use std::sync::{Arc, Mutex};

use bevy_ecs::prelude::Resource;
use bevy_math::Vec2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowedFrameRect {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
}

impl WindowedFrameRect {
    pub fn for_page(pane: Self, header: Option<Self>, visible_pane_count: usize) -> Self {
        let Some(header) = header else {
            return pane;
        };
        let (left, right) = if visible_pane_count == 1 {
            (header.left.ceil(), header.right().floor())
        } else {
            (pane.left.ceil(), pane.right().floor())
        };
        let top = header.bottom().ceil().max(pane.top.ceil());
        let bottom = pane.bottom().floor();
        if right <= left || bottom <= top {
            return pane;
        }
        Self {
            left,
            top,
            width: right - left,
            height: bottom - top,
        }
    }

    pub fn all_corners(layout_hidden: bool, visible_pane_count: usize) -> bool {
        layout_hidden || visible_pane_count > 1
    }

    pub fn right(self) -> f32 {
        self.left + self.width
    }

    pub fn bottom(self) -> f32 {
        self.top + self.height
    }

    pub fn contains(self, point: Vec2) -> bool {
        point.x >= self.left
            && point.x <= self.right()
            && point.y >= self.top
            && point.y <= self.bottom()
    }

    pub fn needs_reveal(became_visible: bool, browser_ready: bool, was_raised: bool) -> bool {
        became_visible || (browser_ready && !was_raised)
    }

    pub fn is_visible(
        renderable: bool,
        tab_active: bool,
        stack_active: bool,
        stack_previous: bool,
    ) -> bool {
        renderable && tab_active && (stack_active || stack_previous)
    }
}

#[derive(Resource, Clone, Default)]
pub struct WindowedPageFrames(Arc<Mutex<Vec<WindowedFrameRect>>>);

pub trait WindowedPageFramesQuery {
    fn windowed_page_changed(&self, previous: Vec2, current: Vec2) -> bool;

    fn windowed_page_edge_contains(&self, point: Vec2, margin: f32) -> bool;

    fn windowed_page_contains_point(&self, x_px: f32, y_px: f32) -> bool;
}

impl WindowedPageFramesQuery for WindowedPageFrames {
    fn windowed_page_changed(&self, previous: Vec2, current: Vec2) -> bool {
        let frames = self.0.lock().unwrap_or_else(|error| error.into_inner());
        let previous = frames.iter().position(|frame| frame.contains(previous));
        let current = frames.iter().position(|frame| frame.contains(current));
        previous != current
    }

    fn windowed_page_edge_contains(&self, point: Vec2, margin: f32) -> bool {
        let frames = self.0.lock().unwrap_or_else(|error| error.into_inner());
        for frame in frames.iter() {
            if !frame.contains(point) {
                continue;
            }
            let distance = (point.x - frame.left)
                .min(frame.right() - point.x)
                .min(point.y - frame.top)
                .min(frame.bottom() - point.y);
            if distance <= margin {
                return true;
            }
        }
        false
    }

    fn windowed_page_contains_point(&self, x_px: f32, y_px: f32) -> bool {
        let point = Vec2::new(x_px, y_px);
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .iter()
            .copied()
            .any(|frame| frame.contains(point))
    }
}

pub trait WindowedPageFramesStore {
    fn set_frames(&self, frames: Vec<WindowedFrameRect>);

    fn bounds(&self) -> Option<WindowedFrameRect>;
}

impl WindowedPageFramesStore for WindowedPageFrames {
    fn set_frames(&self, mut frames: Vec<WindowedFrameRect>) {
        let mut stored = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        std::mem::swap(&mut *stored, &mut frames);
    }

    fn bounds(&self) -> Option<WindowedFrameRect> {
        let frames = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let first = *frames.first()?;
        let mut left = first.left;
        let mut top = first.top;
        let mut right = first.right();
        let mut bottom = first.bottom();
        for frame in &frames[1..] {
            left = left.min(frame.left);
            top = top.min(frame.top);
            right = right.max(frame.right());
            bottom = bottom.max(frame.bottom());
        }
        Some(WindowedFrameRect {
            left,
            top,
            width: right - left,
            height: bottom - top,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crossing_native_surfaces_wakes_but_motion_within_one_surface_does_not() {
        let frames = WindowedPageFrames::default();
        frames.set_frames(vec![
            WindowedFrameRect {
                left: 0.0,
                top: 0.0,
                width: 100.0,
                height: 100.0,
            },
            WindowedFrameRect {
                left: 108.0,
                top: 0.0,
                width: 100.0,
                height: 100.0,
            },
        ]);
        assert!(!frames.windowed_page_changed(Vec2::new(10.0, 10.0), Vec2::new(90.0, 90.0)));
        assert!(frames.windowed_page_changed(Vec2::new(90.0, 50.0), Vec2::new(120.0, 50.0)));
        assert!(frames.windowed_page_changed(Vec2::new(120.0, 50.0), Vec2::new(104.0, 50.0)));
        assert!(frames.windowed_page_edge_contains(Vec2::new(96.0, 50.0), 8.0));
        assert!(!frames.windowed_page_edge_contains(Vec2::new(50.0, 50.0), 8.0));
    }
}
