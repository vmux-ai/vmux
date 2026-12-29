use super::Theme;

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
}
