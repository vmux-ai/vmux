#[cfg(feature = "dom")]
use dioxus::prelude::try_consume_context;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl From<[u8; 3]> for Rgb {
    fn from([r, g, b]: [u8; 3]) -> Self {
        Self(r, g, b)
    }
}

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

    pub fn relative_luminance(self) -> f64 {
        let linear = |channel: u8| {
            let s = f64::from(channel) / 255.0;
            if s <= 0.03928 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(self.0) + 0.7152 * linear(self.1) + 0.0722 * linear(self.2)
    }

    pub fn contrast_ratio(self, other: Self) -> f64 {
        let la = self.relative_luminance();
        let lb = other.relative_luminance();
        let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    pub fn ensure_contrast(self, bg: Self, target_fg: Self, min_ratio: f64) -> Self {
        if self == bg || self.contrast_ratio(bg) >= min_ratio {
            return self;
        }
        let extreme = if bg.relative_luminance() < 0.5 {
            Self(255, 255, 255)
        } else {
            Self(0, 0, 0)
        };
        let target = if target_fg.contrast_ratio(bg) >= min_ratio {
            target_fg
        } else {
            extreme
        };
        let (mut lo, mut hi) = (0usize, 100usize);
        while lo < hi {
            let mid = (lo + hi) / 2;
            if self.lerp(target, mid, 100).contrast_ratio(bg) >= min_ratio {
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }
        self.lerp(target, lo, 100)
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
            muted: bg.lift(fg, 66),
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
            muted: bg.lift(fg, 66),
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

    pub fn is_light(self) -> bool {
        self.bg.relative_luminance() >= 0.5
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

impl Default for Palette {
    fn default() -> Self {
        super::ThemePreset::default().palette()
    }
}

impl From<super::ThemePreset> for Palette {
    fn from(preset: super::ThemePreset) -> Self {
        preset.palette()
    }
}

#[cfg(feature = "dom")]
impl From<vmux_ui::theme::UiThemeTokens> for Palette {
    fn from(tokens: vmux_ui::theme::UiThemeTokens) -> Self {
        let bg = Rgb::from(tokens.bg);
        let fg = Rgb::from(tokens.fg);
        Self {
            bg,
            fg,
            muted: bg.lift(fg, 66),
            header: bg.lift(fg, 7),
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

#[cfg(feature = "dom")]
impl From<(vmux_ui::theme::ThemePreset, vmux_ui::theme::ThemeScheme)> for Palette {
    fn from(pair: (vmux_ui::theme::ThemePreset, vmux_ui::theme::ThemeScheme)) -> Self {
        Self::from(vmux_ui::theme::UiThemeTokens::from(pair))
    }
}

#[cfg(feature = "dom")]
impl From<&vmux_ui::theme::ThemeUiState> for Palette {
    fn from(state: &vmux_ui::theme::ThemeUiState) -> Self {
        Self::from(vmux_ui::theme::UiThemeTokens::from(state))
    }
}

#[cfg(feature = "dom")]
#[derive(bevy_ecs::prelude::Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TuiPalette(pub Palette);

#[cfg(feature = "dom")]
#[derive(bevy_ecs::prelude::Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TuiThemeRef(pub Palette);

#[cfg(feature = "dom")]
impl From<TuiPalette> for TuiThemeRef {
    fn from(palette: TuiPalette) -> Self {
        Self(palette.0)
    }
}

#[cfg(feature = "dom")]
impl From<Palette> for TuiPalette {
    fn from(palette: Palette) -> Self {
        Self(palette)
    }
}

#[cfg(feature = "dom")]
impl From<super::ThemePreset> for TuiPalette {
    fn from(preset: super::ThemePreset) -> Self {
        Self(preset.palette())
    }
}

#[cfg(feature = "dom")]
impl From<vmux_ui::theme::UiThemeTokens> for TuiPalette {
    fn from(tokens: vmux_ui::theme::UiThemeTokens) -> Self {
        Self(Palette::from(tokens))
    }
}

#[cfg(feature = "dom")]
impl From<(vmux_ui::theme::ThemePreset, vmux_ui::theme::ThemeScheme)> for TuiPalette {
    fn from(pair: (vmux_ui::theme::ThemePreset, vmux_ui::theme::ThemeScheme)) -> Self {
        Self(Palette::from(pair))
    }
}

#[cfg(feature = "dom")]
impl From<&vmux_ui::theme::ThemeUiState> for TuiPalette {
    fn from(state: &vmux_ui::theme::ThemeUiState) -> Self {
        Self(Palette::from(state))
    }
}

#[cfg(feature = "dom")]
pub fn use_tui_palette() -> Palette {
    try_consume_context::<TuiPalette>().map_or_else(Palette::default, |palette| palette.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "dom")]
    use vmux_ui::theme::{ThemePreset as UiPreset, ThemeScheme, ThemeUiState, UiThemeTokens};

    #[test]
    fn ensure_contrast_lifts_washed_out_fg_while_keeping_high_contrast_and_hidden_unchanged() {
        let bg = Rgb(36, 41, 51);
        let fg = Rgb(236, 239, 244);
        let dark_green = Rgb(28, 92, 68);
        let lifted = dark_green.ensure_contrast(bg, fg, 4.5);
        assert!(lifted.contrast_ratio(bg) >= 4.5);
        assert!(lifted.1 >= lifted.0 && lifted.1 >= lifted.2);

        let bright = Rgb(230, 237, 243);
        assert_eq!(bright.ensure_contrast(bg, fg, 4.5), bright);
        assert_eq!(bg.ensure_contrast(bg, fg, 4.5), bg);
    }

    #[cfg(feature = "dom")]
    #[test]
    fn tui_palette_maps_from_shared_ui_theme() {
        for preset in UiPreset::ALL {
            let swatch = preset.swatch();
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
            assert!(light.is_light());
            assert!(!dark.is_light());
            assert!(light.fg.contrast_ratio(light.bg) >= 4.5);
            assert!(dark.fg.contrast_ratio(dark.bg) >= 4.5);
        }
    }
}
