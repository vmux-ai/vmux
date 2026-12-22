use std::sync::{Arc, Mutex};

use bevy::prelude::*;

pub(crate) use crate::native_history::{
    HistoryClaims, NativeHistoryPlugin, NativeHistoryReceiveSet,
};
use crate::present::WindowedFrameRect;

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

pub(crate) trait WindowedPageFramesStore {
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
        assert!(frames.windowed_page_changed(Vec2::new(104.0, 50.0), Vec2::new(90.0, 50.0)));
    }
}
