use serde::{Deserialize, Serialize};

pub use crate::driver::theme::ThemeStore;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub fn lerp(self, other: Self, num: usize, den: usize) -> Self {
        if den == 0 {
            return self;
        }
        let mix = |a: u8, b: u8| -> u8 {
            let a = a as i32;
            let b = b as i32;
            (a + ((b - a) * num as i32) / den as i32).clamp(0, 255) as u8
        };
        Self(
            mix(self.0, other.0),
            mix(self.1, other.1),
            mix(self.2, other.2),
        )
    }

    pub fn lift(self, fg: Self, amount: usize) -> Self {
        self.lerp(fg, amount, 100)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub bg: Rgb,
    pub fg: Rgb,
    pub muted: Rgb,
    pub header: Rgb,
    pub surface: Rgb,
    pub primary: Rgb,
    pub accent: Rgb,
    pub gold: Rgb,
    pub green: Rgb,
    pub red: Rgb,
    pub cyan: Rgb,
    ansi16: Option<[Rgb; 16]>,
}

impl Palette {
    pub fn from_ansi(bg: Rgb, fg: Rgb, ansi: [Rgb; 16]) -> Self {
        Self {
            bg,
            fg,
            muted: bg.lift(fg, 58),
            header: bg.lift(fg, 7),
            surface: bg.lift(fg, 18),
            primary: ansi[4],
            accent: ansi[5],
            gold: ansi[3],
            green: ansi[2],
            red: ansi[1],
            cyan: ansi[6],
            ansi16: Some(ansi),
        }
    }

    pub(crate) fn from_desktop(colors: [[u8; 3]; 8]) -> Self {
        let rgb = |c: [u8; 3]| Rgb(c[0], c[1], c[2]);
        let bg = rgb(colors[0]);
        let fg = rgb(colors[1]);
        Self {
            bg,
            fg,
            muted: bg.lift(fg, 58),
            header: bg.lift(fg, 7),
            surface: bg.lift(fg, 18),
            primary: rgb(colors[2]),
            accent: rgb(colors[3]),
            gold: rgb(colors[4]),
            green: rgb(colors[5]),
            red: rgb(colors[6]),
            cyan: rgb(colors[7]),
            ansi16: None,
        }
    }

    pub fn ansi(self, index: u8) -> Rgb {
        if let Some(table) = self.ansi16
            && usize::from(index) < table.len()
        {
            return table[usize::from(index)];
        }
        match index {
            0 => self.bg,
            1 => self.red,
            2 => self.green,
            3 => self.gold,
            4 => self.primary,
            5 => self.accent,
            6 => self.cyan,
            7 => self.fg,
            8 => self.muted,
            9 => self.red.lift(self.fg, 20),
            10 => self.green.lift(self.fg, 20),
            11 => self.gold.lift(self.fg, 20),
            12 => self.primary.lift(self.fg, 20),
            13 => self.accent.lift(self.fg, 20),
            14 => self.cyan.lift(self.fg, 20),
            15 => self.fg,
            16..=231 => {
                let n = index - 16;
                let r = n / 36;
                let g = (n % 36) / 6;
                let b = n % 6;
                let map = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
                Rgb(map(r), map(g), map(b))
            }
            232..=255 => {
                let gray = 8 + (index - 232) * 10;
                Rgb(gray, gray, gray)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemePreset {
    #[default]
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
}
