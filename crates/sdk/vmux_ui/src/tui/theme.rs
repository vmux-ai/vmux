use std::ops::{Add, Not};
use std::str::FromStr;

use serde::{Deserialize, Serialize};

pub use ansi::{AnsiBold, AnsiFgBg, AnsiFgBgBold, AnsiMuted, AnsiPrimary, AnsiText};
pub use color::{Palette, Rgb};
#[cfg(feature = "tui")]
pub use color::{TuiPalette, TuiThemeRef, use_tui_palette};
pub use frame::{SidebarEdge, SpaceHeaderRow};
pub use measure::DisplayWidth;
pub use surface::{HeaderRow, SurfaceRow, ThemeList};
pub use title::{FittedTitle, ShortTitle};
pub use truncate::TruncatedText;

mod ansi;
mod color;
mod frame;
mod measure;
mod palettes;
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
}

impl AsRef<str> for ThemePreset {
    fn as_ref(&self) -> &'static str {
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
}

impl FromStr for ThemePreset {
    type Err = ();

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        let normalized = name.trim().to_ascii_lowercase();
        Self::ALL
            .into_iter()
            .find(|preset| preset.as_ref() == normalized)
            .ok_or(())
    }
}

impl From<ThemePreset> for bool {
    fn from(preset: ThemePreset) -> Self {
        matches!(
            preset,
            ThemePreset::CatppuccinLatte | ThemePreset::GithubLight | ThemePreset::SolarizedLight
        )
    }
}

impl From<(ThemePreset, bool)> for ThemePreset {
    fn from((preset, light): (ThemePreset, bool)) -> Self {
        if light == bool::from(preset) {
            return preset;
        }
        if light {
            match preset {
                Self::CatppuccinMocha | Self::CatppuccinFrappe | Self::CatppuccinMacchiato => {
                    Self::CatppuccinLatte
                }
                Self::SolarizedDark => Self::SolarizedLight,
                _ => Self::GithubLight,
            }
        } else {
            match preset {
                Self::CatppuccinLatte => Self::CatppuccinMocha,
                Self::SolarizedLight => Self::SolarizedDark,
                _ => Self::GithubDark,
            }
        }
    }
}

impl Add<usize> for ThemePreset {
    type Output = Self;

    fn add(self, offset: usize) -> Self::Output {
        let index = Self::ALL
            .iter()
            .position(|preset| *preset == self)
            .unwrap_or(0);
        Self::ALL[(index + offset) % Self::ALL.len()]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Theme {
    pub preset: ThemePreset,
    pub palette: Palette,
    pub color: bool,
}

impl From<(ThemePreset, Palette, bool)> for Theme {
    fn from((preset, palette, color): (ThemePreset, Palette, bool)) -> Self {
        Self {
            preset,
            palette,
            color,
        }
    }
}

impl From<(ThemePreset, bool)> for Theme {
    fn from((preset, color): (ThemePreset, bool)) -> Self {
        Self::from((preset, Palette::from(preset), color))
    }
}

#[cfg(feature = "tui")]
impl From<&crate::theme::ThemeUiState> for Theme {
    fn from(state: &crate::theme::ThemeUiState) -> Self {
        let preset = match state.scheme {
            crate::theme::ThemeScheme::Light => ThemePreset::GithubLight,
            crate::theme::ThemeScheme::Dark => ThemePreset::GithubDark,
        };
        Self::from((preset, Palette::from(state), true))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BarPosition {
    #[default]
    Top,
    Bottom,
}

impl FromStr for BarPosition {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "bottom" | "footer" => Ok(Self::Bottom),
            "top" | "header" => Ok(Self::Top),
            _ => Err(()),
        }
    }
}

impl Not for BarPosition {
    type Output = Self;

    fn not(self) -> Self::Output {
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
        let fitted = String::from(FittedTitle(path, 20));
        assert!(fitted.starts_with('…'));
        assert!(fitted.ends_with("vmux-cloud"));
        assert!(DisplayWidth::from(fitted.as_str()).0 <= 20);
        assert_eq!(String::from(FittedTitle("short-name", 20)), "short-name");
        assert_eq!(String::from(FittedTitle("terminal", 0)), "");
        assert_eq!(String::from(FittedTitle("a/b", 0)), "");
    }

    #[test]
    fn short_title_strips_long_paths_and_stray_parens() {
        assert_eq!(
            String::from(ShortTitle(".../vmux-ai/vmux-cloud)", 22)),
            "vmux-cloud"
        );
        assert_eq!(
            String::from(ShortTitle(
                "~/.vmux/worktrees/vmux-ai/vmux/tui-desktop-zen/target/debug/vmux",
                22
            )),
            "vmux"
        );
        assert_eq!(String::from(ShortTitle("user@host:~/dev/app", 22)), "app");
        assert_eq!(String::from(ShortTitle("Editor", 22)), "Editor");
    }

    #[test]
    fn shared_desktop_frame_primitives_render_sidebar() {
        let theme = Theme::from((ThemePreset::TokyoNight, false));
        let header = String::from(SpaceHeaderRow(theme, "vmx-363", false, 20));
        assert!(header.contains("vmx-363"));
        assert_eq!(String::from(SidebarEdge(theme, false)), "│");
    }
}
