use super::{Rgb, TextMeasure, Theme, ThemeSurface};

#[derive(Clone, Copy)]
pub(crate) struct SplitLayout {
    pub(crate) total_width: usize,
    pub(crate) sidebar_open: bool,
    pub(crate) ratio_pct: usize,
    pub(crate) min_side: usize,
    pub(crate) max_side: usize,
}

impl SplitLayout {
    pub(crate) fn widths(self) -> (usize, usize) {
        if !self.sidebar_open || self.total_width < 78 {
            return (0, self.total_width);
        }
        let side = ((self.total_width * self.ratio_pct) / 100).clamp(self.min_side, self.max_side);
        (side, self.total_width.saturating_sub(side + 1))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ThemeFrame(pub(crate) Theme);

impl ThemeFrame {
    pub(crate) fn space_header_row(self, title: &str, dropdown: bool, width: usize) -> String {
        let content = if dropdown {
            format!(
                " {} {} {}",
                self.0.primary("●"),
                self.0.bold(title),
                self.0.muted("▾")
            )
        } else {
            format!(" {} {}", self.0.primary("●"), self.0.bold(title))
        };
        ThemeSurface(self.0).surface_row(&content, width)
    }

    pub(crate) fn sidebar_column(
        self,
        rows: &[String],
        width: usize,
        height: usize,
        highlighted_edge: bool,
    ) -> Vec<String> {
        let p = self.0.palette();
        let edge_color = if highlighted_edge {
            p.gold
        } else {
            p.bg.lift(p.fg, 20)
        };
        let edge = self.0.fg_bg(edge_color, p.header, "│");
        let inner = width.saturating_sub(1);
        let surface = ThemeSurface(self.0);
        let mut out = Vec::with_capacity(height);
        for index in 0..height {
            let raw = rows.get(index).map(String::as_str).unwrap_or("");
            let body = surface.panel_row(raw, inner);
            out.push(format!("{body}{edge}"));
        }
        out
    }

    pub(crate) fn status_bar_row(
        self,
        mode_bg: Rgb,
        mode_label: &str,
        mid_text: &str,
        right_badge: &str,
        width: usize,
    ) -> String {
        let p = self.0.palette();
        let seg1 = format!(
            "{}{}",
            self.0.fg_bg_bold(p.bg, mode_bg, mode_label),
            self.0.fg_bg(mode_bg, p.surface, "\u{e0b0}")
        );
        let seg2 = format!(
            "{}{}",
            self.0.fg_bg(p.fg, p.surface, mid_text),
            self.0.fg_bg(p.surface, p.header, "\u{e0b0}")
        );
        let right = format!(
            "{}{}",
            self.0.fg_bg(p.surface, p.header, "\u{e0b2}"),
            self.0.fg_bg(p.fg, p.surface, right_badge)
        );
        let right_w = TextMeasure(&right).display_width();
        let left_budget = width.saturating_sub(right_w);
        let left = TextMeasure(&format!("{seg1}{seg2}")).truncate_ellipsis(left_budget);
        let pad = left_budget.saturating_sub(TextMeasure(&left).display_width());
        ThemeSurface(self.0).header_row(&format!("{left}{}{right}", " ".repeat(pad)), width)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ThemePaneBox(pub(crate) Theme);

impl ThemePaneBox {
    pub(crate) fn join_columns(columns: &[Vec<String>], separator: &str) -> Vec<String> {
        let rows = columns.iter().map(Vec::len).max().unwrap_or(0);
        let mut out = Vec::with_capacity(rows);
        for row in 0..rows {
            let line = columns
                .iter()
                .map(|col| col.get(row).map(String::as_str).unwrap_or(""))
                .collect::<Vec<_>>()
                .join(separator);
            out.push(line);
        }
        out
    }

    pub(crate) fn rows(
        self,
        title: &str,
        badge: &str,
        focused: bool,
        width: usize,
        height: usize,
        rows: &[String],
    ) -> Vec<String> {
        if width == 0 || height == 0 {
            return Vec::new();
        }
        let w = width;
        let inner = w.saturating_sub(2);
        let p = self.0.palette();
        let border = if focused {
            p.primary
        } else {
            p.bg.lift(p.fg, 24)
        };
        let header_budget = w.saturating_sub(3);
        let raw_header = if badge.is_empty() {
            format!(" {title} ")
        } else {
            format!(" {badge} {title} ")
        };
        let fitted_header = TextMeasure(&raw_header).truncate_ellipsis(header_budget);
        let header = if focused {
            self.0.fg_bold(p.fg, &fitted_header)
        } else {
            self.0.muted(&fitted_header)
        };
        let fill = header_budget.saturating_sub(TextMeasure(&fitted_header).display_width());
        let top_raw = if w >= 3 {
            format!(
                "{}{header}{}",
                self.0.fg(border, "╭─"),
                self.0.fg(border, &format!("{}╮", "─".repeat(fill)))
            )
        } else {
            self.0.fg(border, &"─".repeat(w))
        };
        let surface = ThemeSurface(self.0);
        let mut out = Vec::with_capacity(height);
        out.push(surface.canvas_row(&top_raw, w));
        if height == 1 {
            return out;
        }
        let side = self.0.fg(border, "│");
        for index in 0..height.saturating_sub(2) {
            let line = rows.get(index).map(String::as_str).unwrap_or("");
            let fitted = TextMeasure(line).truncate_ellipsis(inner);
            let pad = inner.saturating_sub(TextMeasure(&fitted).display_width());
            let row = if w >= 2 {
                format!("{side}{fitted}{}{side}", " ".repeat(pad))
            } else {
                side.clone()
            };
            out.push(surface.canvas_row(&row, w));
        }
        let bottom = if w >= 2 {
            self.0.fg(border, &format!("╰{}╯", "─".repeat(inner)))
        } else {
            self.0.fg(border, "─")
        };
        out.push(surface.canvas_row(&bottom, w));
        out
    }
}
