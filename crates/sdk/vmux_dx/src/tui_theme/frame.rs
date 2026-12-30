use super::{Rgb, TextMeasure, Theme, ThemeSurface};

#[derive(Clone, Copy)]
pub(crate) struct SplitLayout {
    pub(crate) total_width: usize,
    pub(crate) sidebar_open: bool,
    pub(crate) ratio_pct: usize,
    pub(crate) min_side: usize,
    pub(crate) max_side: usize,
}

impl From<SplitLayout> for (usize, usize) {
    fn from(layout: SplitLayout) -> Self {
        if !layout.sidebar_open || layout.total_width < 78 {
            return (0, layout.total_width);
        }
        let side =
            ((layout.total_width * layout.ratio_pct) / 100).clamp(layout.min_side, layout.max_side);
        (side, layout.total_width.saturating_sub(side + 1))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ThemeFrame<'a> {
    pub(crate) theme: Theme,
    pub(crate) rows: &'a [String],
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) highlighted_edge: bool,
}

impl From<ThemeFrame<'_>> for Vec<String> {
    fn from(frame: ThemeFrame<'_>) -> Self {
        let p = frame.theme.palette;
        let edge_color = if frame.highlighted_edge {
            p.gold
        } else {
            Rgb::from((p.bg, p.fg, 20, 100))
        };
        let edge = if frame.theme.color {
            format!(
                "\x1b[38;2;{};{};{};48;2;{};{};{}m│\x1b[0m",
                edge_color.0, edge_color.1, edge_color.2, p.header.0, p.header.1, p.header.2
            )
        } else {
            "│".to_owned()
        };
        let inner = frame.width.saturating_sub(1);
        let bg = format!("\x1b[48;2;{};{};{}m", p.header.0, p.header.1, p.header.2);
        let reset_bg = format!("\x1b[0m{bg}");
        let mut out = Vec::with_capacity(frame.height);
        for index in 0..frame.height {
            let raw = frame.rows.get(index).map(String::as_str).unwrap_or("");
            let trimmed = format!("{:.inner$}", TextMeasure(raw));
            let pad = inner.saturating_sub(usize::from(TextMeasure(&trimmed)));
            let body = if frame.theme.color {
                format!(
                    "{bg}{}{}\x1b[0m",
                    trimmed.replace("\x1b[0m", &reset_bg),
                    " ".repeat(pad)
                )
            } else {
                format!("{trimmed}{}", " ".repeat(pad))
            };
            out.push(format!("{body}{edge}"));
        }
        out
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ThemePaneBox<'a> {
    pub(crate) theme: Theme,
    pub(crate) title: &'a str,
    pub(crate) badge: &'a str,
    pub(crate) focused: bool,
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) rows: &'a [String],
}

impl From<ThemePaneBox<'_>> for Vec<String> {
    fn from(pane: ThemePaneBox<'_>) -> Self {
        if pane.width == 0 || pane.height == 0 {
            return Vec::new();
        }
        let w = pane.width;
        let inner = w.saturating_sub(2);
        let p = pane.theme.palette;
        let border = if pane.focused {
            p.primary
        } else {
            Rgb::from((p.bg, p.fg, 24, 100))
        };
        let style_border = |text: &str| {
            if pane.theme.color {
                format!(
                    "\x1b[38;2;{};{};{}m{text}\x1b[0m",
                    border.0, border.1, border.2
                )
            } else {
                text.to_owned()
            }
        };
        let bg = format!("\x1b[48;2;{};{};{}m", p.bg.0, p.bg.1, p.bg.2);
        let reset_bg = format!("\x1b[0m{bg}");
        let canvas_row = |text: &str| {
            let trimmed = format!("{:.w$}", TextMeasure(text));
            let pad = w.saturating_sub(usize::from(TextMeasure(&trimmed)));
            if pane.theme.color {
                format!(
                    "{bg}{}{}\x1b[0m",
                    trimmed.replace("\x1b[0m", &reset_bg),
                    " ".repeat(pad)
                )
            } else {
                format!("{trimmed}{}", " ".repeat(pad))
            }
        };
        let header_budget = w.saturating_sub(3);
        let raw_header = if pane.badge.is_empty() {
            format!(" {} ", pane.title)
        } else {
            format!(" {} {} ", pane.badge, pane.title)
        };
        let fitted_header = format!("{:.header_budget$}", TextMeasure(&raw_header));
        let header = if pane.focused {
            ThemeSurface::Bold(pane.theme, &fitted_header).to_string()
        } else {
            ThemeSurface::Muted(pane.theme, &fitted_header).to_string()
        };
        let fill = header_budget.saturating_sub(usize::from(TextMeasure(&fitted_header)));
        let top_raw = if w >= 3 {
            format!(
                "{}{header}{}",
                style_border("╭─"),
                style_border(&format!("{}╮", "─".repeat(fill)))
            )
        } else {
            style_border(&"─".repeat(w))
        };
        let mut out = Vec::with_capacity(pane.height);
        out.push(canvas_row(&top_raw));
        if pane.height == 1 {
            return out;
        }
        let side = style_border("│");
        for index in 0..pane.height.saturating_sub(2) {
            let line = pane.rows.get(index).map(String::as_str).unwrap_or("");
            let fitted = format!("{:.inner$}", TextMeasure(line));
            let pad = inner.saturating_sub(usize::from(TextMeasure(&fitted)));
            let row = if w >= 2 {
                format!("{side}{fitted}{}{side}", " ".repeat(pad))
            } else {
                side.clone()
            };
            out.push(canvas_row(&row));
        }
        let bottom = if w >= 2 {
            style_border(&format!("╰{}╯", "─".repeat(inner)))
        } else {
            style_border("─")
        };
        out.push(canvas_row(&bottom));
        out
    }
}
