pub const EDITOR_OVERSCAN_K: f32 = 1.5;
pub const TERMINAL_OVERSCAN_K: f32 = 2.0;
pub const OVERSCAN_FLOOR: u32 = 48;
pub const OVERSCAN_CAP: u32 = 512;
pub const EDGE_TRIGGER_K: f32 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScrollWindow {
    pub total_lines: u32,
    pub top_line: u32,
    pub rows: u32,
}

impl From<(u32, u32, u32)> for ScrollWindow {
    fn from((total_lines, top_line, rows): (u32, u32, u32)) -> Self {
        Self {
            total_lines,
            top_line,
            rows,
        }
    }
}

impl From<(u32, u32, u16)> for ScrollWindow {
    fn from((total_lines, top_line, rows): (u32, u32, u16)) -> Self {
        Self {
            total_lines,
            top_line,
            rows: u32::from(rows),
        }
    }
}

impl From<ScrollWindow> for (u32, u32) {
    fn from(window: ScrollWindow) -> Self {
        let first = window
            .top_line
            .min(window.total_lines.saturating_sub(window.rows));
        let end = first.saturating_add(window.rows).min(window.total_lines);
        (first, end)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewportRows(pub u16);

impl From<(f32, f32)> for ViewportRows {
    fn from((character_height, viewport_height): (f32, f32)) -> Self {
        if character_height <= 0.0 || viewport_height <= 0.0 {
            return Self(0);
        }
        Self((viewport_height / character_height).floor() as u16)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Overscan(pub u32);

impl From<(u16, f32, u32, u32)> for Overscan {
    fn from((visible, factor, floor, cap): (u16, f32, u32, u32)) -> Self {
        let scaled = (visible as f32 * factor).ceil() as u32;
        Self(scaled.clamp(floor, cap))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BottomPadding(pub f32);

impl From<(f32, f32, f32)> for BottomPadding {
    fn from((client_height, padding, character_height): (f32, f32, f32)) -> Self {
        if character_height <= 0.0 {
            return Self(0.0);
        }
        Self((client_height - padding).rem_euclid(character_height))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_clamps_at_end() {
        assert_eq!(
            <(u32, u32)>::from(ScrollWindow {
                total_lines: 10,
                top_line: 8,
                rows: 4,
            }),
            (6, 10)
        );
    }

    #[test]
    fn window_from_top() {
        assert_eq!(
            <(u32, u32)>::from(ScrollWindow {
                total_lines: 10,
                top_line: 0,
                rows: 4,
            }),
            (0, 4)
        );
    }

    #[test]
    fn window_smaller_than_viewport() {
        assert_eq!(
            <(u32, u32)>::from(ScrollWindow {
                total_lines: 3,
                top_line: 0,
                rows: 10,
            }),
            (0, 3)
        );
    }

    #[test]
    fn clamp_caps_at_max_scroll() {
        assert_eq!(
            <(u32, u32)>::from(ScrollWindow {
                total_lines: 10,
                top_line: 99,
                rows: 4,
            })
            .0,
            6
        );
        assert_eq!(
            <(u32, u32)>::from(ScrollWindow {
                total_lines: 10,
                top_line: 2,
                rows: 4,
            })
            .0,
            2
        );
        assert_eq!(
            <(u32, u32)>::from(ScrollWindow {
                total_lines: 3,
                top_line: 5,
                rows: 10,
            })
            .0,
            0
        );
    }

    #[test]
    fn overscan_scales_and_clamps() {
        assert_eq!(Overscan::from((50, 2.0, 48, 512)).0, 100);
        assert_eq!(Overscan::from((10, 2.0, 48, 512)).0, 48);
        assert_eq!(Overscan::from((400, 2.0, 48, 512)).0, 512);
    }

    #[test]
    fn follow_bottom_pad_aligns_pinned_top_edge_to_row_boundary() {
        let cases = [
            (790.0_f32, 4.0_f32, 18.0_f32),
            (800.0, 4.0, 18.0),
            (1013.0, 6.0, 21.0),
            (601.0, 8.0, 16.5),
            (1234.0, 0.0, 19.0),
        ];
        for (client_h, pad, ch) in cases {
            let e = BottomPadding::from((client_h, pad, ch)).0;
            assert!((0.0..ch).contains(&e), "e={e} out of [0,{ch})");
            let total = 200.0_f32;
            let scroll_height = total * ch + 2.0 * pad + e;
            let max_scroll = scroll_height - client_h;
            let misalign = (max_scroll - pad).rem_euclid(ch);
            let misalign = misalign.min(ch - misalign);
            assert!(
                misalign < 1e-2,
                "client_h={client_h} pad={pad} ch={ch} e={e} misalign={misalign}"
            );
        }
    }

    #[test]
    fn follow_bottom_pad_zero_ch_is_safe() {
        assert_eq!(BottomPadding::from((800.0, 4.0, 0.0)).0, 0.0);
    }
}
