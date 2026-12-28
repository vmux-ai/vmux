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

    pub fn join_columns(columns: &[Vec<String>], separator: &str) -> Vec<String> {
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

    pub fn pane_box_rows(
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
        let p = self.palette();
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
        let fitted_header = Self::truncate_ellipsis(&raw_header, header_budget);
        let header = if focused {
            self.fg_bold(p.fg, &fitted_header)
        } else {
            self.muted(&fitted_header)
        };
        let fill = header_budget.saturating_sub(Self::display_width(&fitted_header));
        let top_raw = if w >= 3 {
            format!(
                "{}{header}{}",
                self.fg(border, "╭─"),
                self.fg(border, &format!("{}╮", "─".repeat(fill)))
            )
        } else {
            self.fg(border, &"─".repeat(w))
        };
        let mut out = Vec::with_capacity(height);
        out.push(self.canvas_row(&top_raw, w));
        if height == 1 {
            return out;
        }
        let side = self.fg(border, "│");
        for index in 0..height.saturating_sub(2) {
            let line = rows.get(index).map(String::as_str).unwrap_or("");
            let fitted = Self::truncate_ellipsis(line, inner);
            let pad = inner.saturating_sub(Self::display_width(&fitted));
            let row = if w >= 2 {
                format!("{side}{fitted}{}{side}", " ".repeat(pad))
            } else {
                side.clone()
            };
            out.push(self.canvas_row(&row, w));
        }
        let bottom = if w >= 2 {
            self.fg(border, &format!("╰{}╯", "─".repeat(inner)))
        } else {
            self.fg(border, "─")
        };
        out.push(self.canvas_row(&bottom, w));
        out
    }
}
