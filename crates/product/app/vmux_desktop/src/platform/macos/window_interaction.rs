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

    fn matches(self, other: Self) -> bool {
        let slop = 1.0_f64;

        (self.x - other.x).abs() <= slop
            && (self.y - other.y).abs() <= slop
            && (self.width - other.width).abs() <= slop
            && (self.height - other.height).abs() <= slop
    }

    pub(super) fn resize_edges(self, cursor_x: f64, cursor_y: f64, grip: f64) -> ResizeEdges {
        let right = self.x + self.width;
        let top = self.y + self.height;
        let within_x = cursor_x >= self.x - grip && cursor_x <= right + grip;
        let within_y = cursor_y >= self.y - grip && cursor_y <= top + grip;
        ResizeEdges {
            left: within_y && (cursor_x - self.x).abs() <= grip,
            right: within_y && (cursor_x - right).abs() <= grip,
            bottom: within_x && (cursor_y - self.y).abs() <= grip,
            top: within_x && (cursor_y - top).abs() <= grip,
        }
    }

    pub(super) fn resized(
        self,
        edges: ResizeEdges,
        delta_x: f64,
        delta_y: f64,
        min_width: f64,
        min_height: f64,
    ) -> Self {
        let mut frame = self;
        if edges.left {
            let right = self.x + self.width;
            frame.x = self.x + delta_x;
            frame.width = self.width - delta_x;
            if frame.width < min_width {
                frame.width = min_width;
                frame.x = right - min_width;
            }
        } else if edges.right {
            frame.width = (self.width + delta_x).max(min_width);
        }
        if edges.bottom {
            let top = self.y + self.height;
            frame.y = self.y + delta_y;
            frame.height = self.height - delta_y;
            if frame.height < min_height {
                frame.height = min_height;
                frame.y = top - min_height;
            }
        } else if edges.top {
            frame.height = (self.height + delta_y).max(min_height);
        }
        frame
    }

    pub(super) fn toggle_zoom(current: Self, zoomed: Self, slot: &mut Option<Self>) -> Self {
        if let Some(restore) = *slot
            && current.matches(zoomed)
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

impl ResizeEdges {
    pub(super) fn any(self) -> bool {
        self.left || self.right || self.bottom || self.top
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

impl WindowTitlebarGesture {
    pub(super) fn resolve(click_count: isize, double_click_action: Option<&str>) -> Self {
        if click_count < 2 {
            return Self::Drag;
        }
        match double_click_action {
            Some("Minimize") => Self::Miniaturize,
            Some("None") => Self::Ignore,
            _ => Self::Zoom,
        }
    }

    pub(super) fn motion_should_wake(
        dragging: bool,
        over_windowed_page: bool,
        was_over_windowed_page: bool,
        key_window: bool,
        page_changed: bool,
    ) -> bool {
        dragging || page_changed || !over_windowed_page || !was_over_windowed_page || !key_window
    }

    pub(super) fn scroll_should_wake(
        layout_pointer_inside: bool,
        sampled_over_windowed_page: bool,
        native_webview: bool,
    ) -> bool {
        !native_webview && (layout_pointer_inside || !sampled_over_windowed_page)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct TitlebarClick {
    pub(super) at: f64,
    pub(super) x: f32,
    pub(super) y: f32,
}

impl TitlebarClick {
    fn repeats(self, earlier: Self, interval: f64, slop_px: f32) -> bool {
        self.at >= earlier.at
            && self.at - earlier.at <= interval
            && (self.x - earlier.x).abs() <= slop_px
            && (self.y - earlier.y).abs() <= slop_px
    }

    pub(super) fn count_in(self, slot: &mut Option<Self>, interval: f64, slop_px: f32) -> isize {
        let Some(earlier) = *slot else {
            *slot = Some(self);
            return 1;
        };
        if !self.repeats(earlier, interval, slop_px) {
            *slot = Some(self);
            return 1;
        }
        *slot = None;
        2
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
        assert!(WindowTitlebarGesture::motion_should_wake(
            true, true, true, true, false
        ));
        assert!(!WindowTitlebarGesture::motion_should_wake(
            false, true, true, true, false
        ));
        assert!(WindowTitlebarGesture::motion_should_wake(
            false, true, true, true, true
        ));
        for (over, previous, key) in [
            (false, true, true),
            (true, false, true),
            (true, true, false),
        ] {
            assert!(WindowTitlebarGesture::motion_should_wake(
                false, over, previous, key, false
            ));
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
            frame.resize_edges(100.0, 100.0, 8.0),
            ResizeEdges {
                left: true,
                bottom: true,
                ..Default::default()
            }
        );
        assert_eq!(
            frame.resize_edges(900.0, 700.0, 8.0),
            ResizeEdges {
                right: true,
                top: true,
                ..Default::default()
            }
        );
        assert_eq!(
            frame.resize_edges(500.0, 100.0, 8.0),
            ResizeEdges {
                bottom: true,
                ..Default::default()
            }
        );
        assert!(!frame.resize_edges(500.0, 400.0, 8.0).any());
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
            frame.resized(edges, 50.0, 50.0, 200.0, 120.0),
            WindowFrame {
                x: 150.0,
                y: 150.0,
                width: 750.0,
                height: 550.0,
            }
        );
        assert_eq!(
            frame.resized(edges, 750.0, 550.0, 200.0, 120.0),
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
            assert_eq!(
                WindowTitlebarGesture::scroll_should_wake(layout, windowed, native),
                wake
            );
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
            first.count_in(&mut clicks, 0.5, 8.0),
            again.count_in(&mut clicks, 0.5, 8.0),
            third.count_in(&mut clicks, 0.5, 8.0),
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
        first.count_in(&mut late, 0.5, 8.0);
        assert_eq!(
            TitlebarClick { at: 10.9, ..first }.count_in(&mut late, 0.5, 8.0),
            1
        );

        let mut far = None;
        first.count_in(&mut far, 0.5, 8.0);
        assert_eq!(
            TitlebarClick {
                at: 10.2,
                x: 440.0,
                ..first
            }
            .count_in(&mut far, 0.5, 8.0),
            1
        );
    }

    #[test]
    fn a_second_click_on_the_titlebar_follows_the_system_double_click_action() {
        assert_eq!(
            WindowTitlebarGesture::resolve(1, Some("Minimize")),
            WindowTitlebarGesture::Drag
        );
        assert_eq!(
            WindowTitlebarGesture::resolve(2, Some("Minimize")),
            WindowTitlebarGesture::Miniaturize
        );
        assert_eq!(
            WindowTitlebarGesture::resolve(2, Some("None")),
            WindowTitlebarGesture::Ignore
        );
        assert_eq!(
            WindowTitlebarGesture::resolve(2, Some("Maximize")),
            WindowTitlebarGesture::Zoom
        );
        assert_eq!(
            WindowTitlebarGesture::resolve(2, None),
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

        first.count_in(&mut clicks, 0.5, 8.0);
        clicks = None;

        assert_eq!(
            TitlebarClick { at: 10.2, ..first }.count_in(&mut clicks, 0.5, 8.0),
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

        let zoomed = WindowFrame::toggle_zoom(windowed, visible, &mut zoom);
        let restored = WindowFrame::toggle_zoom(zoomed, visible, &mut zoom);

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
        WindowFrame::toggle_zoom(windowed, visible, &mut zoom);

        let rezoomed = WindowFrame::toggle_zoom(moved, visible, &mut zoom);
        let restored = WindowFrame::toggle_zoom(rezoomed, visible, &mut zoom);

        assert_eq!(rezoomed, visible);
        assert_eq!(restored, moved);
    }
}
