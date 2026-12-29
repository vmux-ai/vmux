use super::{Theme, ThemePreset};

impl Theme {
    pub fn surface_row(self, text: &str, width: usize) -> String {
        let color = self.palette().surface;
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

    pub fn header_row(self, text: &str, width: usize) -> String {
        let color = self.palette().header;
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

    pub fn panel_row(self, text: &str, width: usize) -> String {
        self.header_row(text, width)
    }

    pub fn swatches(self, preset: ThemePreset) -> String {
        let p = preset.palette();
        [p.primary, p.accent, p.green]
            .into_iter()
            .map(|rgb| {
                if self.color {
                    format!("\x1b[38;2;{};{};{}m●\x1b[0m", rgb.0, rgb.1, rgb.2)
                } else {
                    "●".to_owned()
                }
            })
            .collect::<Vec<_>>()
            .join("")
    }

    pub fn theme_list(self, active: ThemePreset) -> String {
        let green = self.palette().green;
        let mut out = String::new();
        for preset in ThemePreset::ALL {
            let marker = if preset == active {
                if self.color {
                    format!("\x1b[38;2;{};{};{}m★\x1b[0m", green.0, green.1, green.2)
                } else {
                    "★".to_owned()
                }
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
