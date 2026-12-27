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

impl Rgb {
    pub(crate) fn lerp(self, other: Self, num: usize, den: usize) -> Self {
        if den == 0 {
            return self;
        }
        let mix = |a: u8, b: u8| -> u8 {
            let a = i32::from(a);
            let b = i32::from(b);
            (a + ((b - a) * num as i32) / den as i32).clamp(0, 255) as u8
        };
        Self(
            mix(self.0, other.0),
            mix(self.1, other.1),
            mix(self.2, other.2),
        )
    }

    pub(crate) fn lift(self, fg: Self, amount: usize) -> Self {
        self.lerp(fg, amount, 100)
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

    pub(crate) fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|preset| *preset == self)
            .unwrap_or(0)
    }

    pub(crate) fn next(self) -> Self {
        Self::ALL[(self.index() + 1) % Self::ALL.len()]
    }

    pub(crate) fn prev(self) -> Self {
        Self::ALL[(self.index() + Self::ALL.len() - 1) % Self::ALL.len()]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Theme {
    pub(crate) preset: ThemePreset,
    palette: Palette,
    pub(crate) color: bool,
}

impl Theme {
    pub(crate) fn new(preset: ThemePreset, color: bool) -> Self {
        Self {
            preset,
            palette: Palette::from(preset),
            color,
        }
    }

    pub(crate) fn palette(self) -> Palette {
        self.palette
    }

    pub(crate) fn fg(self, rgb: Rgb, text: &str) -> String {
        if self.color {
            format!("\x1b[38;2;{};{};{}m{text}\x1b[0m", rgb.0, rgb.1, rgb.2)
        } else {
            text.to_owned()
        }
    }

    pub(crate) fn fg_bold(self, rgb: Rgb, text: &str) -> String {
        if self.color {
            format!("\x1b[1;38;2;{};{};{}m{text}\x1b[0m", rgb.0, rgb.1, rgb.2)
        } else {
            text.to_owned()
        }
    }

    pub(crate) fn fg_bg_bold(self, fg: Rgb, bg: Rgb, text: &str) -> String {
        if self.color {
            format!(
                "\x1b[1;38;2;{};{};{};48;2;{};{};{}m{text}\x1b[0m",
                fg.0, fg.1, fg.2, bg.0, bg.1, bg.2
            )
        } else {
            text.to_owned()
        }
    }

    pub(crate) fn fg_bg(self, fg: Rgb, bg: Rgb, text: &str) -> String {
        if self.color {
            format!(
                "\x1b[38;2;{};{};{};48;2;{};{};{}m{text}\x1b[0m",
                fg.0, fg.1, fg.2, bg.0, bg.1, bg.2
            )
        } else {
            text.to_owned()
        }
    }

    pub(crate) fn bold(self, text: &str) -> String {
        self.fg_bold(self.palette.fg, text)
    }

    pub(crate) fn text(self, text: &str) -> String {
        self.fg(self.palette.fg, text)
    }

    pub(crate) fn muted(self, text: &str) -> String {
        self.fg(self.palette.muted, text)
    }

    pub(crate) fn primary(self, text: &str) -> String {
        self.fg(self.palette.primary, text)
    }

    pub(crate) fn accent(self, text: &str) -> String {
        self.fg(self.palette.accent, text)
    }

    pub(crate) fn gold(self, text: &str) -> String {
        self.fg(self.palette.gold, text)
    }

    pub(crate) fn green(self, text: &str) -> String {
        self.fg(self.palette.green, text)
    }

    pub(crate) fn red(self, text: &str) -> String {
        self.fg(self.palette.red, text)
    }
}
