use super::{Rgb, Theme, ThemePreset};

impl Theme {
    pub fn surface_row(self, text: &str, width: usize) -> String {
        self.bg_row(self.palette().surface, text, width)
    }

    pub fn header_row(self, text: &str, width: usize) -> String {
        self.bg_row(self.palette().header, text, width)
    }

    pub fn panel_row(self, text: &str, width: usize) -> String {
        self.bg_row(self.palette().header, text, width)
    }

    pub fn canvas_row(self, text: &str, width: usize) -> String {
        self.bg_row(self.palette().bg, text, width)
    }

    fn bg_row(self, color: Rgb, text: &str, width: usize) -> String {
        let trimmed = Self::truncate_ellipsis(text, width);
        let pad = width.saturating_sub(Self::display_width(&trimmed));
        if self.color {
            let bg = format!("\x1b[48;2;{};{};{}m", color.0, color.1, color.2);
            let body = trimmed.replace("\x1b[0m", &format!("\x1b[0m{bg}"));
            format!("{bg}{body}{}\x1b[0m", " ".repeat(pad))
        } else {
            format!("{trimmed}{}", " ".repeat(pad))
        }
    }

    pub fn swatches(self, preset: ThemePreset) -> String {
        let p = preset.palette();
        [p.primary, p.accent, p.green]
            .into_iter()
            .map(|rgb| self.fg(rgb, "●"))
            .collect::<Vec<_>>()
            .join("")
    }

    pub fn theme_list(self, active: ThemePreset) -> String {
        let mut out = String::new();
        for preset in ThemePreset::ALL {
            let marker = if preset == active {
                self.green("★")
            } else {
                " ".into()
            };
            let swatches = self.swatches(preset);
            let name = if preset == active {
                self.bold(preset.id())
            } else {
                preset.id().to_owned()
            };
            out.push_str(&format!("  {marker} {swatches}  {name}\n"));
        }
        out
    }
}
