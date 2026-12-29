use super::{Theme, ThemePreset};

#[derive(Clone, Copy)]
pub(crate) struct ThemeSurface(pub(crate) Theme);

impl ThemeSurface {
    pub(crate) fn theme_list(self, active: ThemePreset) -> String {
        let mut out = String::new();
        for preset in ThemePreset::ALL {
            let marker = if preset == active {
                if self.0.color {
                    format!("{}★\x1b[0m", self.0.palette.green)
                } else {
                    "★".to_owned()
                }
            } else {
                " ".into()
            };
            let swatches = Theme::from((preset, self.0.color));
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
