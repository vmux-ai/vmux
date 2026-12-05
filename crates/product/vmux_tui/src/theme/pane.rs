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
        let w = width.max(18);
        let inner = w.saturating_sub(2);
        let p = self.palette();
        let border = if focused {
            p.primary
        } else {
            p.bg.lift(p.fg, 24)
        };
        let title_s = if focused {
            self.fg_bold(p.fg, title)
        } else {
            self.muted(title)
        };
        let badge_s = if focused {
            self.fg(p.primary, badge)
        } else {
            self.muted(badge)
        };
        let header = if badge.is_empty() {
            format!(" {title_s} ")
        } else {
            format!(" {badge_s} {title_s} ")
        };
        let fill = w.saturating_sub(3 + Self::display_width(&header));
        let top_raw = format!(
            "{}{header}{}",
            self.fg(border, "╭─"),
            self.fg(border, &format!("{}╮", "─".repeat(fill)))
        );
        let mut out = Vec::with_capacity(height);
        out.push(self.canvas_row(&top_raw, w));
        let side = self.fg(border, "│");
        for index in 0..height.saturating_sub(2) {
            let line = rows.get(index).map(String::as_str).unwrap_or("");
            let fitted = Self::truncate_ellipsis(line, inner);
            let pad = inner.saturating_sub(Self::display_width(&fitted));
            out.push(self.canvas_row(&format!("{side}{fitted}{}{side}", " ".repeat(pad)), w));
        }
        out.push(self.canvas_row(&self.fg(border, &format!("╰{}╯", "─".repeat(inner))), w));
        out
    }
}
