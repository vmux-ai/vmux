use super::Theme;

impl Theme {
    pub fn desktop_split_widths(
        total_width: usize,
        sidebar_open: bool,
        ratio_pct: usize,
        min_side: usize,
        max_side: usize,
    ) -> (usize, usize) {
        if !sidebar_open || total_width < 78 {
            return (0, total_width);
        }
        let side = ((total_width * ratio_pct) / 100).clamp(min_side, max_side);
        (side, total_width.saturating_sub(side + 1))
    }
}
