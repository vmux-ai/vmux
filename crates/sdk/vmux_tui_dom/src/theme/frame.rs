use super::{Rgb, Theme};

impl Theme {
    pub fn space_header_row(self, title: &str, dropdown: bool, width: usize) -> String {
        let content = if dropdown {
            format!(
                " {} {} {}",
                self.primary("●"),
                self.bold(title),
                self.muted("▾")
            )
        } else {
            format!(" {} {}", self.primary("●"), self.bold(title))
        };
        self.surface_row(&content, width)
    }

    pub fn sidebar_edge(self, highlighted: bool) -> String {
        let p = self.palette();
        let edge_color = if highlighted {
            p.gold
        } else {
            p.bg.lift(p.fg, 20)
        };
        self.fg_bg(edge_color, p.header, "│")
    }

    pub fn sidebar_column(
        self,
        rows: &[String],
        width: usize,
        height: usize,
        highlighted_edge: bool,
    ) -> Vec<String> {
        let inner = width.saturating_sub(1);
        let edge = self.sidebar_edge(highlighted_edge);
        let mut out = Vec::with_capacity(height);
        for index in 0..height {
            let raw = rows.get(index).map(String::as_str).unwrap_or("");
            let body = self.panel_row(raw, inner);
            out.push(format!("{body}{edge}"));
        }
        out
    }

    pub fn status_bar_row(
        self,
        mode_bg: Rgb,
        mode_label: &str,
        mid_text: &str,
        right_badge: &str,
        width: usize,
    ) -> String {
        let p = self.palette();
        let seg1 = format!(
            "{}{}",
            self.fg_bg_bold(p.bg, mode_bg, mode_label),
            self.fg_bg(mode_bg, p.surface, "\u{e0b0}")
        );
        let seg2 = format!(
            "{}{}",
            self.fg_bg(p.fg, p.surface, mid_text),
            self.fg_bg(p.surface, p.header, "\u{e0b0}")
        );
        let right = format!(
            "{}{}",
            self.fg_bg(p.surface, p.header, "\u{e0b2}"),
            self.fg_bg(p.fg, p.surface, right_badge)
        );
        let right_w = Self::display_width(&right);
        let left_budget = width.saturating_sub(right_w);
        let left = Self::truncate_ellipsis(&format!("{seg1}{seg2}"), left_budget);
        let pad = left_budget.saturating_sub(Self::display_width(&left));
        self.header_row(&format!("{left}{}{right}", " ".repeat(pad)), width)
    }
}
