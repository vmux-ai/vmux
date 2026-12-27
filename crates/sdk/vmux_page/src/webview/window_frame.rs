use bevy_ecs::prelude::Component;
use bevy_math::Vec2;
use tokio::sync::watch;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowedFrameRect {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowedPageRectInput {
    pub pane: WindowedFrameRect,
    pub header: Option<WindowedFrameRect>,
    pub visible_pane_count: usize,
}

impl From<WindowedPageRectInput> for WindowedFrameRect {
    fn from(input: WindowedPageRectInput) -> Self {
        let Some(header) = input.header else {
            return input.pane;
        };
        let header_right = header.left + header.width;
        let pane_right = input.pane.left + input.pane.width;
        let (left, right) = if input.visible_pane_count == 1 {
            (header.left.ceil(), header_right.floor())
        } else {
            (input.pane.left.ceil(), pane_right.floor())
        };
        let top = (header.top + header.height)
            .ceil()
            .max(input.pane.top.ceil());
        let bottom = (input.pane.top + input.pane.height).floor();
        if right <= left || bottom <= top {
            return input.pane;
        }
        Self {
            left,
            top,
            width: right - left,
            height: bottom - top,
        }
    }
}

pub struct WindowedFrameHit(pub WindowedFrameRect, pub Vec2);

impl From<WindowedFrameHit> for bool {
    fn from(WindowedFrameHit(frame, point): WindowedFrameHit) -> Self {
        point.x >= frame.left
            && point.x <= frame.left + frame.width
            && point.y >= frame.top
            && point.y <= frame.top + frame.height
    }
}

#[derive(Clone)]
pub struct WindowedFrameMailbox(pub watch::Sender<Vec<WindowedFrameRect>>);

impl Default for WindowedFrameMailbox {
    fn default() -> Self {
        let (tx, _) = watch::channel(Vec::new());
        Self(tx)
    }
}

#[derive(Clone, Copy)]
pub struct WindowedPageChanged<'a> {
    pub mailbox: &'a WindowedFrameMailbox,
    pub previous: Vec2,
    pub current: Vec2,
}

impl From<WindowedPageChanged<'_>> for bool {
    fn from(query: WindowedPageChanged<'_>) -> Self {
        let frames = query.mailbox.0.borrow();
        let previous = frames
            .iter()
            .position(|frame| bool::from(WindowedFrameHit(*frame, query.previous)));
        let current = frames
            .iter()
            .position(|frame| bool::from(WindowedFrameHit(*frame, query.current)));
        previous != current
    }
}

#[derive(Clone, Copy)]
pub struct WindowedPageEdgeContains<'a> {
    pub mailbox: &'a WindowedFrameMailbox,
    pub point: Vec2,
    pub margin: f32,
}

impl From<WindowedPageEdgeContains<'_>> for bool {
    fn from(query: WindowedPageEdgeContains<'_>) -> Self {
        let frames = query.mailbox.0.borrow();
        for frame in frames.iter() {
            if !bool::from(WindowedFrameHit(*frame, query.point)) {
                continue;
            }
            let right = frame.left + frame.width;
            let bottom = frame.top + frame.height;
            let distance = (query.point.x - frame.left)
                .min(right - query.point.x)
                .min(query.point.y - frame.top)
                .min(bottom - query.point.y);
            if distance <= query.margin {
                return true;
            }
        }
        false
    }
}

pub struct WindowedPagePointQuery<'a>(pub &'a WindowedFrameMailbox, pub f32, pub f32);

impl From<WindowedPagePointQuery<'_>> for bool {
    fn from(WindowedPagePointQuery(mailbox, x_px, y_px): WindowedPagePointQuery<'_>) -> Self {
        let point = Vec2::new(x_px, y_px);
        mailbox
            .0
            .borrow()
            .iter()
            .copied()
            .any(|frame| bool::from(WindowedFrameHit(frame, point)))
    }
}

impl From<&WindowedFrameMailbox> for Option<WindowedFrameRect> {
    fn from(mailbox: &WindowedFrameMailbox) -> Self {
        let frames = mailbox.0.borrow();
        let first = *frames.first()?;
        let mut left = first.left;
        let mut top = first.top;
        let mut right = first.left + first.width;
        let mut bottom = first.top + first.height;
        for frame in &frames[1..] {
            left = left.min(frame.left);
            top = top.min(frame.top);
            right = right.max(frame.left + frame.width);
            bottom = bottom.max(frame.top + frame.height);
        }
        Some(WindowedFrameRect {
            left,
            top,
            width: right - left,
            height: bottom - top,
        })
    }
}

#[derive(Component, Clone, Default)]
pub struct WindowedPageFrames(pub WindowedFrameMailbox);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crossing_native_surfaces_wakes_but_motion_within_one_surface_does_not() {
        let frames = WindowedPageFrames::default();
        frames.0.0.send_replace(vec![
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
        assert!(!bool::from(WindowedPageChanged {
            mailbox: &frames.0,
            previous: Vec2::new(10.0, 10.0),
            current: Vec2::new(90.0, 90.0),
        }));
        assert!(bool::from(WindowedPageChanged {
            mailbox: &frames.0,
            previous: Vec2::new(90.0, 50.0),
            current: Vec2::new(120.0, 50.0),
        }));
        assert!(bool::from(WindowedPageChanged {
            mailbox: &frames.0,
            previous: Vec2::new(120.0, 50.0),
            current: Vec2::new(104.0, 50.0),
        }));
        assert!(bool::from(WindowedPageEdgeContains {
            mailbox: &frames.0,
            point: Vec2::new(96.0, 50.0),
            margin: 8.0,
        }));
        assert!(!bool::from(WindowedPageEdgeContains {
            mailbox: &frames.0,
            point: Vec2::new(50.0, 50.0),
            margin: 8.0,
        }));
    }
}
