#[cfg(feature = "tui")]
use dioxus::prelude::try_consume_context;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl From<[u8; 3]> for Rgb {
    fn from([r, g, b]: [u8; 3]) -> Self {
        Self(r, g, b)
    }
}

impl From<(Self, Self, usize, usize)> for Rgb {
    fn from((start, other, num, den): (Self, Self, usize, usize)) -> Self {
        if den == 0 {
            return start;
        }
        let mix = |a: u8, b: u8| -> u8 {
            let a = a as i32;
            let b = b as i32;
            (a + ((b - a) * num as i32) / den as i32).clamp(0, 255) as u8
        };
        Self(
            mix(start.0, other.0),
            mix(start.1, other.1),
            mix(start.2, other.2),
        )
    }
}

impl From<(Self, Self, Self, f64)> for Rgb {
    fn from((fg, bg, target_fg, min_ratio): (Self, Self, Self, f64)) -> Self {
        let luminance = |rgb: Self| {
            let linear = |channel: u8| {
                let s = f64::from(channel) / 255.0;
                if s <= 0.03928 {
                    s / 12.92
                } else {
                    ((s + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * linear(rgb.0) + 0.7152 * linear(rgb.1) + 0.0722 * linear(rgb.2)
        };
        let contrast_ratio = |a: Self, b: Self| {
            let la = luminance(a);
            let lb = luminance(b);
            let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
            (hi + 0.05) / (lo + 0.05)
        };
        if fg == bg || contrast_ratio(fg, bg) >= min_ratio {
            return fg;
        }
        let extreme = if luminance(bg) < 0.5 {
            Self(255, 255, 255)
        } else {
            Self(0, 0, 0)
        };
        let target = if contrast_ratio(target_fg, bg) >= min_ratio {
            target_fg
        } else {
            extreme
        };
        let (mut lo, mut hi) = (0usize, 100usize);
        while lo < hi {
            let mid = (lo + hi) / 2;
            if contrast_ratio(Self::from((fg, target, mid, 100)), bg) >= min_ratio {
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }
        Self::from((fg, target, lo, 100))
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

impl From<[[u8; 3]; 8]> for Palette {
    fn from(colors: [[u8; 3]; 8]) -> Self {
        let bg = Rgb::from(colors[0]);
        let fg = Rgb::from(colors[1]);
        Self {
            bg,
            fg,
            muted: Rgb::from((bg, fg, 66, 100)),
            header: Rgb::from((bg, fg, 7, 100)),
            surface: Rgb::from((bg, fg, 18, 100)),
            primary: Rgb::from(colors[2]),
            accent: Rgb::from(colors[3]),
            gold: Rgb::from(colors[4]),
            green: Rgb::from(colors[5]),
            red: Rgb::from(colors[6]),
            cyan: Rgb::from(colors[7]),
            ansi16: None,
        }
    }
}

impl From<(Rgb, Rgb, [Rgb; 16])> for Palette {
    fn from((bg, fg, ansi): (Rgb, Rgb, [Rgb; 16])) -> Self {
        Self {
            bg,
            fg,
            muted: Rgb::from((bg, fg, 66, 100)),
            header: Rgb::from((bg, fg, 7, 100)),
            surface: Rgb::from((bg, fg, 18, 100)),
            primary: ansi[4],
            accent: ansi[5],
            gold: ansi[3],
            green: ansi[2],
            red: ansi[1],
            cyan: ansi[6],
            ansi16: Some(ansi),
        }
    }
}

impl From<Palette> for bool {
    fn from(palette: Palette) -> Self {
        let linear = |channel: u8| {
            let s = f64::from(channel) / 255.0;
            if s <= 0.03928 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(palette.bg.0)
            + 0.7152 * linear(palette.bg.1)
            + 0.0722 * linear(palette.bg.2)
            >= 0.5
    }
}

impl From<(Palette, u8)> for Rgb {
    fn from((palette, index): (Palette, u8)) -> Self {
        if let Some(table) = palette.ansi16
            && usize::from(index) < table.len()
        {
            return table[usize::from(index)];
        }
        match index {
            0 => palette.bg,
            1 => palette.red,
            2 => palette.green,
            3 => palette.gold,
            4 => palette.primary,
            5 => palette.accent,
            6 => palette.cyan,
            7 => palette.fg,
            8 => palette.muted,
            9 => Self::from((palette.red, palette.fg, 20, 100)),
            10 => Self::from((palette.green, palette.fg, 20, 100)),
            11 => Self::from((palette.gold, palette.fg, 20, 100)),
            12 => Self::from((palette.primary, palette.fg, 20, 100)),
            13 => Self::from((palette.accent, palette.fg, 20, 100)),
            14 => Self::from((palette.cyan, palette.fg, 20, 100)),
            15 => palette.fg,
            16..=231 => {
                let n = index - 16;
                let r = n / 36;
                let g = (n % 36) / 6;
                let b = n % 6;
                let map = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
                Self(map(r), map(g), map(b))
            }
            232..=255 => {
                let gray = 8 + (index - 232) * 10;
                Self(gray, gray, gray)
            }
        }
    }
}

impl Default for Palette {
    fn default() -> Self {
        Self::from(super::ThemePreset::default())
    }
}

#[cfg(feature = "tui")]
impl From<crate::theme::UiThemeTokens> for Palette {
    fn from(tokens: crate::theme::UiThemeTokens) -> Self {
        let bg = Rgb::from(tokens.bg);
        let fg = Rgb::from(tokens.fg);
        Self {
            bg,
            fg,
            muted: Rgb::from((bg, fg, 66, 100)),
            header: Rgb::from((bg, fg, 7, 100)),
            surface: Rgb::from(tokens.surface),
            primary: Rgb::from(tokens.primary),
            accent: Rgb::from(tokens.accent),
            gold: Rgb::from(tokens.warning),
            green: Rgb::from(tokens.success),
            red: Rgb::from(tokens.destructive),
            cyan: Rgb::from(tokens.info),
            ansi16: None,
        }
    }
}

#[cfg(feature = "tui")]
impl From<(crate::theme::ThemePreset, crate::theme::ThemeScheme)> for Palette {
    fn from(pair: (crate::theme::ThemePreset, crate::theme::ThemeScheme)) -> Self {
        Self::from(crate::theme::UiThemeTokens::from(pair))
    }
}

#[cfg(feature = "tui")]
impl From<&crate::theme::ThemeUiState> for Palette {
    fn from(state: &crate::theme::ThemeUiState) -> Self {
        Self::from(crate::theme::UiThemeTokens::from(state))
    }
}

#[cfg(feature = "tui")]
#[derive(bevy_ecs::prelude::Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TuiPalette(pub Palette);

#[cfg(feature = "tui")]
#[derive(bevy_ecs::prelude::Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TuiThemeRef(pub Palette);

#[cfg(feature = "tui")]
impl From<TuiPalette> for TuiThemeRef {
    fn from(palette: TuiPalette) -> Self {
        Self(palette.0)
    }
}

#[cfg(feature = "tui")]
impl From<Palette> for TuiPalette {
    fn from(palette: Palette) -> Self {
        Self(palette)
    }
}

#[cfg(feature = "tui")]
impl From<super::ThemePreset> for TuiPalette {
    fn from(preset: super::ThemePreset) -> Self {
        Self(Palette::from(preset))
    }
}

#[cfg(feature = "tui")]
impl From<crate::theme::UiThemeTokens> for TuiPalette {
    fn from(tokens: crate::theme::UiThemeTokens) -> Self {
        Self(Palette::from(tokens))
    }
}

#[cfg(feature = "tui")]
impl From<(crate::theme::ThemePreset, crate::theme::ThemeScheme)> for TuiPalette {
    fn from(pair: (crate::theme::ThemePreset, crate::theme::ThemeScheme)) -> Self {
        Self(Palette::from(pair))
    }
}

#[cfg(feature = "tui")]
impl From<&crate::theme::ThemeUiState> for TuiPalette {
    fn from(state: &crate::theme::ThemeUiState) -> Self {
        Self(Palette::from(state))
    }
}

#[cfg(feature = "tui")]
pub fn use_tui_palette() -> Palette {
    try_consume_context::<TuiPalette>().map_or_else(Palette::default, |palette| palette.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "tui")]
    use crate::theme::{
        ThemePreset as UiPreset, ThemeScheme, ThemeSwatch, ThemeUiState, UiThemeTokens,
    };

    fn contrast_ratio(a: Rgb, b: Rgb) -> f64 {
        let luminance = |rgb: Rgb| {
            let linear = |channel: u8| {
                let s = f64::from(channel) / 255.0;
                if s <= 0.03928 {
                    s / 12.92
                } else {
                    ((s + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * linear(rgb.0) + 0.7152 * linear(rgb.1) + 0.0722 * linear(rgb.2)
        };
        let la = luminance(a);
        let lb = luminance(b);
        let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn ensure_contrast_lifts_washed_out_fg_while_keeping_high_contrast_and_hidden_unchanged() {
        let bg = Rgb(36, 41, 51);
        let fg = Rgb(236, 239, 244);
        let dark_green = Rgb(28, 92, 68);
        let lifted = Rgb::from((dark_green, bg, fg, 4.5));
        assert!(contrast_ratio(lifted, bg) >= 4.5);
        assert!(lifted.1 >= lifted.0 && lifted.1 >= lifted.2);

        let bright = Rgb(230, 237, 243);
        assert_eq!(Rgb::from((bright, bg, fg, 4.5)), bright);
        assert_eq!(Rgb::from((bg, bg, fg, 4.5)), bg);
    }

    #[cfg(feature = "tui")]
    #[test]
    fn tui_palette_maps_from_shared_ui_theme() {
        for preset in UiPreset::ALL {
            let swatch = ThemeSwatch::from(preset);
            let light_state = ThemeUiState {
                preset,
                scheme: ThemeScheme::Light,
                ..ThemeUiState::default()
            };
            let dark_state = ThemeUiState {
                preset,
                scheme: ThemeScheme::Dark,
                ..ThemeUiState::default()
            };
            let light = TuiPalette::from(&light_state).0;
            let dark = TuiPalette::from(&dark_state).0;
            let light_tokens = UiThemeTokens::from((preset, ThemeScheme::Light));
            let dark_tokens = UiThemeTokens::from((preset, ThemeScheme::Dark));

            assert_eq!(light, Palette::from((preset, ThemeScheme::Light)));
            assert_eq!(dark, Palette::from((preset, ThemeScheme::Dark)));
            assert_eq!(light.bg, Rgb::from(swatch.light_bg));
            assert_eq!(light.surface, Rgb::from(swatch.light_surface));
            assert_eq!(light.fg, Rgb::from(swatch.light_fg));
            assert_eq!(light.accent, Rgb::from(swatch.accent));
            assert_eq!(light.green, Rgb::from(light_tokens.success));
            assert_eq!(dark.bg, Rgb::from(swatch.dark_bg));
            assert_eq!(dark.surface, Rgb::from(swatch.dark_surface));
            assert_eq!(dark.fg, Rgb::from(swatch.dark_fg));
            assert_eq!(dark.accent, Rgb::from(swatch.accent));
            assert_eq!(dark.green, Rgb::from(dark_tokens.success));
            assert!(bool::from(light));
            assert!(!bool::from(dark));
            assert!(contrast_ratio(light.fg, light.bg) >= 4.5);
            assert!(contrast_ratio(dark.fg, dark.bg) >= 4.5);
        }
    }
}
