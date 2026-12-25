use serde::{Deserialize, Serialize};

pub use color::{Palette, Rgb};
#[cfg(feature = "dom")]
pub use color::{TuiPalette, TuiThemeRef, use_tui_palette};

mod ansi;
mod color;
mod frame;
mod measure;
mod palettes;
mod pane;
mod surface;
mod title;
mod truncate;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemePreset {
    CatppuccinMocha,
    CatppuccinLatte,
    CatppuccinFrappe,
    CatppuccinMacchiato,
    TokyoNight,
    Dracula,
    RosePine,
    Kanagawa,
    Nord,
    GruvboxDark,
    OneDark,
    #[default]
    GithubDark,
    GithubLight,
    SolarizedDark,
    SolarizedLight,
}

impl ThemePreset {
    pub const ALL: [Self; 15] = [
        Self::CatppuccinMocha,
        Self::CatppuccinLatte,
        Self::CatppuccinFrappe,
        Self::CatppuccinMacchiato,
        Self::TokyoNight,
        Self::Dracula,
        Self::RosePine,
        Self::Kanagawa,
        Self::Nord,
        Self::GruvboxDark,
        Self::OneDark,
        Self::GithubDark,
        Self::GithubLight,
        Self::SolarizedDark,
        Self::SolarizedLight,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::CatppuccinMocha => "catppuccin-mocha",
            Self::CatppuccinLatte => "catppuccin-latte",
            Self::CatppuccinFrappe => "catppuccin-frappe",
            Self::CatppuccinMacchiato => "catppuccin-macchiato",
            Self::TokyoNight => "tokyo-night",
            Self::Dracula => "dracula",
            Self::RosePine => "rose-pine",
            Self::Kanagawa => "kanagawa",
            Self::Nord => "nord",
            Self::GruvboxDark => "gruvbox-dark",
            Self::OneDark => "one-dark",
            Self::GithubDark => "github-dark",
            Self::GithubLight => "github-light",
            Self::SolarizedDark => "solarized-dark",
            Self::SolarizedLight => "solarized-light",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        let normalized = name.trim().to_ascii_lowercase();
        Self::ALL
            .into_iter()
            .find(|preset| preset.id() == normalized)
    }

    pub fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|preset| *preset == self)
            .unwrap_or(0)
    }

    pub fn is_light(self) -> bool {
        matches!(
            self,
            Self::CatppuccinLatte | Self::GithubLight | Self::SolarizedLight
        )
    }

    pub fn for_scheme(self, light: bool) -> Self {
        if light == self.is_light() {
            return self;
        }
        if light {
            match self {
                Self::CatppuccinMocha | Self::CatppuccinFrappe | Self::CatppuccinMacchiato => {
                    Self::CatppuccinLatte
                }
                Self::SolarizedDark => Self::SolarizedLight,
                _ => Self::GithubLight,
            }
        } else {
            match self {
                Self::CatppuccinLatte => Self::CatppuccinMocha,
                Self::SolarizedLight => Self::SolarizedDark,
                _ => Self::GithubDark,
            }
        }
    }

    pub fn next(self) -> Self {
        Self::ALL[(self.index() + 1) % Self::ALL.len()]
    }

    pub fn prev(self) -> Self {
        Self::ALL[(self.index() + Self::ALL.len() - 1) % Self::ALL.len()]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Theme {
    pub preset: ThemePreset,
    palette: Palette,
    pub color: bool,
}

impl Theme {
    pub fn new(preset: ThemePreset, color: bool) -> Self {
        Self::with_palette(preset, preset.palette(), color)
    }

    pub fn with_palette(preset: ThemePreset, palette: Palette, color: bool) -> Self {
        Self {
            preset,
            palette,
            color,
        }
    }

    pub fn palette(self) -> Palette {
        self.palette
    }
}

#[cfg(feature = "dom")]
impl From<&vmux_ui::theme::ThemeUiState> for Theme {
    fn from(state: &vmux_ui::theme::ThemeUiState) -> Self {
        let preset = match state.scheme {
            vmux_ui::theme::ThemeScheme::Light => ThemePreset::GithubLight,
            vmux_ui::theme::ThemeScheme::Dark => ThemePreset::GithubDark,
        };
        Self::with_palette(preset, Palette::from(state), true)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BarPosition {
    #[default]
    Top,
    Bottom,
}

impl BarPosition {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "bottom" | "footer" => Some(Self::Bottom),
            "top" | "header" => Some(Self::Top),
            _ => None,
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::Bottom => Self::Top,
            Self::Top => Self::Bottom,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_title_keeps_trailing_path_segments() {
        let path = "~/.vmux/projects/github.com/vmux-ai/vmux-cloud";
        let fitted = Theme::fit_title(path, 20);
        assert!(fitted.starts_with('…'));
        assert!(fitted.ends_with("vmux-cloud"));
        assert!(Theme::display_width(&fitted) <= 20);
        assert_eq!(Theme::fit_title("short-name", 20), "short-name");
        assert_eq!(Theme::fit_title("terminal", 0), "");
        assert_eq!(Theme::fit_title("a/b", 0), "");
    }

    #[test]
    fn short_title_strips_long_paths_and_stray_parens() {
        assert_eq!(
            Theme::short_title(".../vmux-ai/vmux-cloud)", 22),
            "vmux-cloud"
        );
        assert_eq!(
            Theme::short_title(
                "~/.vmux/worktrees/vmux-ai/vmux/tui-desktop-zen/target/debug/vmux",
                22
            ),
            "vmux"
        );
        assert_eq!(Theme::short_title("user@host:~/dev/app", 22), "app");
        assert_eq!(Theme::short_title("Editor", 22), "Editor");
    }

    #[test]
    fn shared_desktop_frame_primitives_render_sidebar_status_bar_and_pane_box() {
        let theme = Theme::new(ThemePreset::TokyoNight, false);
        assert_eq!(Theme::desktop_split_widths(70, true, 30, 24, 36), (0, 70));
        assert_eq!(Theme::desktop_split_widths(100, true, 30, 24, 36), (30, 69));
        let header = theme.space_header_row("vmx-363", false, 20);
        assert!(header.contains("vmx-363"));
        let side = theme.sidebar_column(&[header], 21, 3, false);
        assert_eq!(side.len(), 3);
        assert!(side.iter().all(|row| row.ends_with('│')));
        let bar = theme.status_bar_row(
            theme.palette().primary,
            " ● build ",
            " vmux://build/vmx-363 ",
            " 50% ",
            60,
        );
        assert!(bar.contains("vmux://build/vmx-363"));
        assert!(bar.contains("50%"));
        let pane = theme.pane_box_rows("Logs", "FOLLOW", true, 30, 4, &[" line 1".into()]);
        assert_eq!(pane.len(), 4);
        assert!(pane[0].starts_with("╭─"));
        assert!(pane[3].starts_with('╰'));
    }
}
