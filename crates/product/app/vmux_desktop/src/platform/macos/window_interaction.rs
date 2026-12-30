use bevy_ecs::prelude::Component;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct WindowFrame {
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) width: f64,
    pub(super) height: f64,
}

impl WindowFrame {
    pub(super) const GRIP_PX: f64 = 8.0;
}

impl From<(WindowFrame, f64, f64, f64)> for ResizeEdges {
    fn from((frame, cursor_x, cursor_y, grip): (WindowFrame, f64, f64, f64)) -> Self {
        let right = frame.x + frame.width;
        let top = frame.y + frame.height;
        let within_x = cursor_x >= frame.x - grip && cursor_x <= right + grip;
        let within_y = cursor_y >= frame.y - grip && cursor_y <= top + grip;
        Self {
            left: within_y && (cursor_x - frame.x).abs() <= grip,
            right: within_y && (cursor_x - right).abs() <= grip,
            bottom: within_x && (cursor_y - frame.y).abs() <= grip,
            top: within_x && (cursor_y - top).abs() <= grip,
        }
    }
}

impl From<(WindowFrame, ResizeEdges, f64, f64, f64, f64)> for WindowFrame {
    fn from(
        (origin, edges, delta_x, delta_y, min_width, min_height): (
            WindowFrame,
            ResizeEdges,
            f64,
            f64,
            f64,
            f64,
        ),
    ) -> Self {
        let mut frame = origin;
        if edges.left {
            let right = origin.x + origin.width;
            frame.x = origin.x + delta_x;
            frame.width = origin.width - delta_x;
            if frame.width < min_width {
                frame.width = min_width;
                frame.x = right - min_width;
            }
        } else if edges.right {
            frame.width = (origin.width + delta_x).max(min_width);
        }
        if edges.bottom {
            let top = origin.y + origin.height;
            frame.y = origin.y + delta_y;
            frame.height = origin.height - delta_y;
            if frame.height < min_height {
                frame.height = min_height;
                frame.y = top - min_height;
            }
        } else if edges.top {
            frame.height = (origin.height + delta_y).max(min_height);
        }
        frame
    }
}

impl From<(WindowFrame, WindowFrame, &mut Option<WindowFrame>)> for WindowFrame {
    fn from((current, zoomed, slot): (WindowFrame, WindowFrame, &mut Option<WindowFrame>)) -> Self {
        let slop = 1.0_f64;
        let matches = (current.x - zoomed.x).abs() <= slop
            && (current.y - zoomed.y).abs() <= slop
            && (current.width - zoomed.width).abs() <= slop
            && (current.height - zoomed.height).abs() <= slop;
        if let Some(restore) = *slot
            && matches
        {
            *slot = None;
            return restore;
        }
        *slot = Some(current);
        zoomed
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ResizeEdges {
    pub(super) left: bool,
    pub(super) right: bool,
    pub(super) bottom: bool,
    pub(super) top: bool,
}

impl From<ResizeEdges> for bool {
    fn from(edges: ResizeEdges) -> Self {
        edges.left || edges.right || edges.bottom || edges.top
    }
}

#[derive(Component, Clone, Copy, Debug, Default)]
pub(super) struct WindowResizeDrag {
    pub(super) active: bool,
    pub(super) frame: WindowFrame,
    pub(super) cursor_x: f64,
    pub(super) cursor_y: f64,
    pub(super) min_width: f64,
    pub(super) min_height: f64,
    pub(super) edges: ResizeEdges,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WindowTitlebarGesture {
    Drag,
    Zoom,
    Miniaturize,
    Ignore,
}

impl From<(isize, Option<&str>)> for WindowTitlebarGesture {
    fn from((click_count, double_click_action): (isize, Option<&str>)) -> Self {
        if click_count < 2 {
            return Self::Drag;
        }
        match double_click_action {
            Some("Minimize") => Self::Miniaturize,
            Some("None") => Self::Ignore,
            _ => Self::Zoom,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct InputShouldWake(pub(super) bool);

impl From<(bool, bool, bool, bool, bool)> for InputShouldWake {
    fn from(
        (dragging, over_windowed_page, was_over_windowed_page, key_window, page_changed): (
            bool,
            bool,
            bool,
            bool,
            bool,
        ),
    ) -> Self {
        Self(
            dragging
                || page_changed
                || !over_windowed_page
                || !was_over_windowed_page
                || !key_window,
        )
    }
}

impl From<(bool, bool, bool)> for InputShouldWake {
    fn from(
        (layout_pointer_inside, sampled_over_windowed_page, native_webview): (bool, bool, bool),
    ) -> Self {
        Self(!native_webview && (layout_pointer_inside || !sampled_over_windowed_page))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct TitlebarClick {
    pub(super) at: f64,
    pub(super) x: f32,
    pub(super) y: f32,
}

#[derive(Clone, Copy)]
pub(super) struct TitlebarClickCount(pub(super) isize);

impl From<(TitlebarClick, &mut Option<TitlebarClick>, f64, f32)> for TitlebarClickCount {
    fn from(
        (click, slot, interval, slop_px): (TitlebarClick, &mut Option<TitlebarClick>, f64, f32),
    ) -> Self {
        let Some(earlier) = *slot else {
            *slot = Some(click);
            return Self(1);
        };
        let repeats = click.at >= earlier.at
            && click.at - earlier.at <= interval
            && (click.x - earlier.x).abs() <= slop_px
            && (click.y - earlier.y).abs() <= slop_px;
        if !repeats {
            *slot = Some(click);
            return Self(1);
        }
        *slot = None;
        Self(2)
    }
}

#[derive(Component, Default)]
pub(super) struct TitlebarClicks(pub(super) Option<TitlebarClick>);

#[derive(Component, Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct WindowZoom(pub(super) Option<WindowFrame>);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_pane_drag_wakes_while_ordinary_pointer_motion_stays_asleep() {
        assert!(InputShouldWake::from((true, true, true, true, false)).0);
        assert!(!InputShouldWake::from((false, true, true, true, false)).0);
        assert!(InputShouldWake::from((false, true, true, true, true)).0);
        for (over, previous, key) in [
            (false, true, true),
            (true, false, true),
            (true, true, false),
        ] {
            assert!(InputShouldWake::from((false, over, previous, key, false)).0);
        }
    }

    #[test]
    fn window_resize_detects_edges_and_corners() {
        let frame = WindowFrame {
            x: 100.0,
            y: 100.0,
            width: 800.0,
            height: 600.0,
        };

        assert_eq!(
            ResizeEdges::from((frame, 100.0, 100.0, 8.0)),
            ResizeEdges {
                left: true,
                bottom: true,
                ..Default::default()
            }
        );
        assert_eq!(
            ResizeEdges::from((frame, 900.0, 700.0, 8.0)),
            ResizeEdges {
                right: true,
                top: true,
                ..Default::default()
            }
        );
        assert_eq!(
            ResizeEdges::from((frame, 500.0, 100.0, 8.0)),
            ResizeEdges {
                bottom: true,
                ..Default::default()
            }
        );
        assert!(!bool::from(ResizeEdges::from((frame, 500.0, 400.0, 8.0))));
    }

    #[test]
    fn corner_resize_updates_both_axes_and_clamps_minimum() {
        let frame = WindowFrame {
            x: 100.0,
            y: 100.0,
            width: 800.0,
            height: 600.0,
        };
        let edges = ResizeEdges {
            left: true,
            bottom: true,
            ..Default::default()
        };

        assert_eq!(
            WindowFrame::from((frame, edges, 50.0, 50.0, 200.0, 120.0)),
            WindowFrame {
                x: 150.0,
                y: 150.0,
                width: 750.0,
                height: 550.0,
            }
        );
        assert_eq!(
            WindowFrame::from((frame, edges, 750.0, 550.0, 200.0, 120.0)),
            WindowFrame {
                x: 700.0,
                y: 580.0,
                width: 200.0,
                height: 120.0,
            }
        );
    }

    #[test]
    fn native_webview_scroll_does_not_wake_layout_when_its_pointer_cache_is_stale() {
        for (layout, windowed, native, wake) in [
            (false, false, false, true),
            (false, true, false, false),
            (true, false, false, true),
            (true, true, false, true),
            (false, false, true, false),
            (false, true, true, false),
            (true, false, true, false),
            (true, true, true, false),
        ] {
            assert_eq!(InputShouldWake::from((layout, windowed, native)).0, wake);
        }
    }

    #[test]
    fn a_quick_second_click_in_the_same_spot_is_a_double_and_a_third_is_not() {
        let mut clicks = None;
        let first = TitlebarClick {
            at: 10.0,
            x: 400.0,
            y: 20.0,
        };
        let again = TitlebarClick {
            at: 10.2,
            x: 403.0,
            y: 22.0,
        };
        let third = TitlebarClick { at: 10.3, ..again };

        let counts = [
            TitlebarClickCount::from((first, &mut clicks, 0.5, 8.0)).0,
            TitlebarClickCount::from((again, &mut clicks, 0.5, 8.0)).0,
            TitlebarClickCount::from((third, &mut clicks, 0.5, 8.0)).0,
        ];

        assert_eq!(counts, [1, 2, 1]);
    }

    #[test]
    fn a_second_click_too_late_or_too_far_away_starts_over() {
        let first = TitlebarClick {
            at: 10.0,
            x: 400.0,
            y: 20.0,
        };
        let mut late = None;
        let _ = TitlebarClickCount::from((first, &mut late, 0.5, 8.0));
        assert_eq!(
            TitlebarClickCount::from((TitlebarClick { at: 10.9, ..first }, &mut late, 0.5, 8.0)).0,
            1
        );

        let mut far = None;
        let _ = TitlebarClickCount::from((first, &mut far, 0.5, 8.0));
        assert_eq!(
            TitlebarClickCount::from((
                TitlebarClick {
                    at: 10.2,
                    x: 440.0,
                    ..first
                },
                &mut far,
                0.5,
                8.0
            ))
            .0,
            1
        );
    }

    #[test]
    fn a_second_click_on_the_titlebar_follows_the_system_double_click_action() {
        assert_eq!(
            WindowTitlebarGesture::from((1, Some("Minimize"))),
            WindowTitlebarGesture::Drag
        );
        assert_eq!(
            WindowTitlebarGesture::from((2, Some("Minimize"))),
            WindowTitlebarGesture::Miniaturize
        );
        assert_eq!(
            WindowTitlebarGesture::from((2, Some("None"))),
            WindowTitlebarGesture::Ignore
        );
        assert_eq!(
            WindowTitlebarGesture::from((2, Some("Maximize"))),
            WindowTitlebarGesture::Zoom
        );
        assert_eq!(
            WindowTitlebarGesture::from((2, None)),
            WindowTitlebarGesture::Zoom
        );
    }

    #[test]
    fn leaving_the_drag_region_forgets_the_first_titlebar_click() {
        let mut clicks = None;
        let first = TitlebarClick {
            at: 10.0,
            x: 400.0,
            y: 20.0,
        };

        let _ = TitlebarClickCount::from((first, &mut clicks, 0.5, 8.0));
        clicks = None;

        assert_eq!(
            TitlebarClickCount::from((TitlebarClick { at: 10.2, ..first }, &mut clicks, 0.5, 8.0))
                .0,
            1
        );
    }

    #[test]
    fn zooming_twice_puts_the_window_back_where_it_started() {
        let windowed = WindowFrame {
            x: 240.0,
            y: 180.0,
            width: 900.0,
            height: 600.0,
        };
        let visible = WindowFrame {
            x: 0.0,
            y: 0.0,
            width: 1512.0,
            height: 944.0,
        };
        let mut zoom = None;

        let zoomed = WindowFrame::from((windowed, visible, &mut zoom));
        let restored = WindowFrame::from((zoomed, visible, &mut zoom));

        assert_eq!(zoomed, visible);
        assert_eq!(restored, windowed);
    }

    #[test]
    fn moving_a_zoomed_window_makes_the_next_zoom_remember_where_it_was_moved_to() {
        let windowed = WindowFrame {
            x: 240.0,
            y: 180.0,
            width: 900.0,
            height: 600.0,
        };
        let visible = WindowFrame {
            x: 0.0,
            y: 0.0,
            width: 1512.0,
            height: 944.0,
        };
        let moved = WindowFrame {
            x: 40.0,
            y: 60.0,
            ..visible
        };
        let mut zoom = None;
        let _ = WindowFrame::from((windowed, visible, &mut zoom));

        let rezoomed = WindowFrame::from((moved, visible, &mut zoom));
        let restored = WindowFrame::from((rezoomed, visible, &mut zoom));

        assert_eq!(rezoomed, visible);
        assert_eq!(restored, moved);
    }
}
