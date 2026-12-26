use super::{Palette, Rgb, TextMeasure, Theme, ThemePreset};

#[derive(Clone, Copy)]
pub(crate) struct ThemeSurface(pub(crate) Theme);

impl ThemeSurface {
    pub(crate) fn surface_row(self, text: &str, width: usize) -> String {
        self.bg_row(self.0.palette().surface, text, width)
    }

    pub(crate) fn header_row(self, text: &str, width: usize) -> String {
        self.bg_row(self.0.palette().header, text, width)
    }

    pub(crate) fn panel_row(self, text: &str, width: usize) -> String {
        self.bg_row(self.0.palette().header, text, width)
    }

    pub(crate) fn canvas_row(self, text: &str, width: usize) -> String {
        self.bg_row(self.0.palette().bg, text, width)
    }

    fn bg_row(self, color: Rgb, text: &str, width: usize) -> String {
        let trimmed = TextMeasure(text).truncate_ellipsis(width);
        let pad = width.saturating_sub(TextMeasure(&trimmed).display_width());
        if self.0.color {
            let bg = format!("\x1b[48;2;{};{};{}m", color.0, color.1, color.2);
            let body = trimmed.replace("\x1b[0m", &format!("\x1b[0m{bg}"));
            format!("{bg}{body}{}\x1b[0m", " ".repeat(pad))
        } else {
            format!("{trimmed}{}", " ".repeat(pad))
        }
    }

    pub(crate) fn swatches(self, preset: ThemePreset) -> String {
        let p = Palette::from(preset);
        [p.primary, p.accent, p.green]
            .into_iter()
            .map(|rgb| self.0.fg(rgb, "●"))
            .collect::<Vec<_>>()
            .join("")
    }

    pub(crate) fn theme_list(self, active: ThemePreset) -> String {
        let mut out = String::new();
        for preset in ThemePreset::ALL {
            let marker = if preset == active {
                self.0.green("★")
            } else {
                " ".into()
            };
            let swatches = self.swatches(preset);
            let name = if preset == active {
                self.0.bold(preset.id())
            } else {
                preset.id().to_owned()
            };
            out.push_str(&format!("  {marker} {swatches}  {name}\n"));
        }
        out
    }
}
