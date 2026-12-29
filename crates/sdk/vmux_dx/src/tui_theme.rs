use std::fmt;

use serde::{Deserialize, Serialize};

pub(crate) use frame::{SplitLayout, ThemeFrame, ThemePaneBox};
pub(crate) use measure::{TextMeasure, TextTitle};
pub(crate) use surface::ThemeSurface;

mod frame;
mod measure;
mod palettes;
mod surface;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum BarPosition {
    #[default]
    Top,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rgb(pub(crate) u8, pub(crate) u8, pub(crate) u8);

impl From<(Rgb, Rgb, usize, usize)> for Rgb {
    fn from((start, other, num, den): (Rgb, Rgb, usize, usize)) -> Self {
        if den == 0 {
            return start;
        }
        let mix = |a: u8, b: u8| -> u8 {
            let a = i32::from(a);
            let b = i32::from(b);
            (a + ((b - a) * num as i32) / den as i32).clamp(0, 255) as u8
        };
        Self(
            mix(start.0, other.0),
            mix(start.1, other.1),
            mix(start.2, other.2),
        )
    }
}

impl Rgb {
    pub(crate) fn lift(self, fg: Self, amount: usize) -> Self {
        Self::from((self, fg, amount, 100))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Palette {
    pub(crate) bg: Rgb,
    pub(crate) fg: Rgb,
    pub(crate) muted: Rgb,
    pub(crate) header: Rgb,
    pub(crate) surface: Rgb,
    pub(crate) primary: Rgb,
    pub(crate) accent: Rgb,
    pub(crate) gold: Rgb,
    pub(crate) green: Rgb,
    pub(crate) red: Rgb,
    pub(crate) cyan: Rgb,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ThemePreset {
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

impl From<ThemePreset> for usize {
    fn from(preset: ThemePreset) -> Self {
        ThemePreset::ALL
            .iter()
            .position(|candidate| *candidate == preset)
            .unwrap_or(0)
    }
}

impl From<(ThemePreset, isize)> for ThemePreset {
    fn from((preset, delta): (ThemePreset, isize)) -> Self {
        let len = ThemePreset::ALL.len() as isize;
        let idx = (usize::from(preset) as isize + delta).rem_euclid(len) as usize;
        ThemePreset::ALL[idx]
    }
}

impl ThemePreset {
    pub(crate) const ALL: [Self; 15] = [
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

    pub(crate) fn id(self) -> &'static str {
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

    pub(crate) fn parse(name: &str) -> Option<Self> {
        let normalized = name.trim().to_ascii_lowercase();
        Self::ALL
            .into_iter()
            .find(|preset| preset.id() == normalized)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Theme {
    pub(crate) preset: ThemePreset,
    pub(crate) palette: Palette,
    pub(crate) color: bool,
}

impl From<(ThemePreset, bool)> for Theme {
    fn from((preset, color): (ThemePreset, bool)) -> Self {
        Self {
            preset,
            palette: Palette::from(preset),
            color,
        }
    }
}

impl fmt::Display for Theme {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for rgb in [
            self.palette.primary,
            self.palette.accent,
            self.palette.green,
        ] {
            if self.color {
                write!(f, "\x1b[38;2;{};{};{}m●\x1b[0m", rgb.0, rgb.1, rgb.2)?;
            } else {
                f.write_str("●")?;
            }
        }
        Ok(())
    }
}

impl Theme {
    pub(crate) fn bold(self, text: &str) -> String {
        if self.color {
            let rgb = self.palette.fg;
            format!("\x1b[1;38;2;{};{};{}m{text}\x1b[0m", rgb.0, rgb.1, rgb.2)
        } else {
            text.to_owned()
        }
    }

    pub(crate) fn muted(self, text: &str) -> String {
        if self.color {
            let rgb = self.palette.muted;
            format!("\x1b[38;2;{};{};{}m{text}\x1b[0m", rgb.0, rgb.1, rgb.2)
        } else {
            text.to_owned()
        }
    }

    pub(crate) fn primary(self, text: &str) -> String {
        if self.color {
            let rgb = self.palette.primary;
            format!("\x1b[38;2;{};{};{}m{text}\x1b[0m", rgb.0, rgb.1, rgb.2)
        } else {
            text.to_owned()
        }
    }

    pub(crate) fn accent(self, text: &str) -> String {
        if self.color {
            let rgb = self.palette.accent;
            format!("\x1b[38;2;{};{};{}m{text}\x1b[0m", rgb.0, rgb.1, rgb.2)
        } else {
            text.to_owned()
        }
    }

    pub(crate) fn gold(self, text: &str) -> String {
        if self.color {
            let rgb = self.palette.gold;
            format!("\x1b[38;2;{};{};{}m{text}\x1b[0m", rgb.0, rgb.1, rgb.2)
        } else {
            text.to_owned()
        }
    }

    pub(crate) fn green(self, text: &str) -> String {
        if self.color {
            let rgb = self.palette.green;
            format!("\x1b[38;2;{};{};{}m{text}\x1b[0m", rgb.0, rgb.1, rgb.2)
        } else {
            text.to_owned()
        }
    }
}
