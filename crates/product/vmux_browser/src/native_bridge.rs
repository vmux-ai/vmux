use bevy::math::Vec2;
use bevy_cef::core::prelude::NativeMouseButtons;

pub(crate) use crate::native_history::{
    HistoryClaims, NativeHistoryPlugin, NativeHistoryReceiveSet,
};
use crate::platform::{BrowserPlatform, Host};
#[cfg(test)]
use crate::present::WindowedFrameRect;

pub struct NativeBridge;

impl NativeBridge {
    pub fn windowed_page_changed(previous: Vec2, current: Vec2) -> bool {
        Host::windowed_page_changed(previous, current)
    }

    pub fn windowed_page_edge_contains(point: Vec2, margin: f32) -> bool {
        Host::windowed_page_edge_contains(point, margin)
    }

    pub fn windowed_page_contains_point(x_px: f32, y_px: f32) -> bool {
        Host::windowed_page_contains_point(x_px, y_px)
    }

    pub fn command_bar_contains_point(x_px: f32, y_px: f32) -> bool {
        Host::command_bar_contains_point(x_px, y_px)
    }

    pub fn queue_command_bar_pointer_move(x: f32, y: f32, buttons: NativeMouseButtons) -> bool {
        Host::queue_command_bar_pointer_move(x, y, buttons)
    }

    pub fn queue_command_bar_pointer_button(x: f32, y: f32, button: u8, released: bool) -> bool {
        Host::queue_command_bar_pointer_button(x, y, button, released)
    }

    #[cfg(test)]
    pub(crate) fn frame_contains(frame: WindowedFrameRect, point: Vec2) -> bool {
        point.x >= frame.left
            && point.x <= frame.right()
            && point.y >= frame.top
            && point.y <= frame.bottom()
    }

    #[cfg(test)]
    pub(crate) fn crosses_frames(frames: &[WindowedFrameRect], from: Vec2, to: Vec2) -> bool {
        let previous = frames
            .iter()
            .position(|frame| Self::frame_contains(*frame, from));
        let current = frames
            .iter()
            .position(|frame| Self::frame_contains(*frame, to));
        previous != current
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crossing_native_surfaces_wakes_but_motion_within_one_surface_does_not() {
        let frames = [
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
        ];
        assert!(!NativeBridge::crosses_frames(
            &frames,
            Vec2::new(10.0, 10.0),
            Vec2::new(90.0, 90.0)
        ));
        assert!(NativeBridge::crosses_frames(
            &frames,
            Vec2::new(90.0, 50.0),
            Vec2::new(120.0, 50.0)
        ));
        assert!(NativeBridge::crosses_frames(
            &frames,
            Vec2::new(120.0, 50.0),
            Vec2::new(104.0, 50.0)
        ));
        assert!(NativeBridge::crosses_frames(
            &frames,
            Vec2::new(104.0, 50.0),
            Vec2::new(90.0, 50.0)
        ));
    }
}
