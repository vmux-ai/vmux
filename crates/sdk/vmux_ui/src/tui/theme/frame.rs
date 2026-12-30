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
        let edge_color = match highlighted {
            true => p.gold,
            false => Rgb::from((p.bg, p.fg, 20, 100)),
        };
        self.fg_bg(edge_color, p.header, "│")
    }
}
