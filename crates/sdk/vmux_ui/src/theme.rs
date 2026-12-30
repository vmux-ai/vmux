use std::str::FromStr;

use vmux_api::avatar::IdenticonVariant;

#[vmux_api::contract(Copy, Eq, Default)]
pub enum ThemeScheme {
    Light,
    #[default]
    Dark,
}

impl From<ThemeScheme> for &'static str {
    fn from(value: ThemeScheme) -> Self {
        match value {
            ThemeScheme::Light => "light",
            ThemeScheme::Dark => "dark",
        }
    }
}

#[vmux_api::contract(Copy, Eq, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemePreset {
    #[default]
    Default,
    Paper,
    Latte,
    Sakura,
    Ocean,
    StudioDusk,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThemeSwatch {
    pub id: &'static str,
    pub light_bg: [u8; 3],
    pub light_surface: [u8; 3],
    pub light_fg: [u8; 3],
    pub dark_bg: [u8; 3],
    pub dark_surface: [u8; 3],
    pub dark_fg: [u8; 3],
    pub accent: [u8; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiThemeTokens {
    pub id: &'static str,
    pub is_light: bool,
    pub bg: [u8; 3],
    pub surface: [u8; 3],
    pub fg: [u8; 3],
    pub primary: [u8; 3],
    pub accent: [u8; 3],
    pub warning: [u8; 3],
    pub success: [u8; 3],
    pub destructive: [u8; 3],
    pub info: [u8; 3],
}

impl From<(ThemePreset, ThemeScheme)> for UiThemeTokens {
    fn from((preset, scheme): (ThemePreset, ThemeScheme)) -> Self {
        let swatch = ThemeSwatch::from(preset);
        let is_light = matches!(scheme, ThemeScheme::Light);
        let (bg, surface, fg, warning, success, destructive, info) = if is_light {
            (
                swatch.light_bg,
                swatch.light_surface,
                swatch.light_fg,
                [133, 86, 0],
                [21, 108, 46],
                [184, 28, 38],
                [19, 105, 112],
            )
        } else {
            (
                swatch.dark_bg,
                swatch.dark_surface,
                swatch.dark_fg,
                [227, 179, 65],
                [86, 211, 100],
                [255, 123, 114],
                [86, 212, 221],
            )
        };
        Self {
            id: swatch.id,
            is_light,
            bg,
            surface,
            fg,
            primary: swatch.accent,
            accent: swatch.accent,
            warning,
            success,
            destructive,
            info,
        }
    }
}

impl From<&ThemeUiState> for UiThemeTokens {
    fn from(state: &ThemeUiState) -> Self {
        Self::from((state.preset, state.scheme))
    }
}

impl FromStr for ThemePreset {
    type Err = ();

    fn from_str(id: &str) -> Result<Self, Self::Err> {
        match id {
            "default" => Ok(Self::Default),
            "paper" => Ok(Self::Paper),
            "latte" => Ok(Self::Latte),
            "sakura" => Ok(Self::Sakura),
            "ocean" => Ok(Self::Ocean),
            "studio-dusk" => Ok(Self::StudioDusk),
            _ => Err(()),
        }
    }
}

impl ThemePreset {
    pub const ALL: [Self; 6] = [
        Self::Default,
        Self::Paper,
        Self::Latte,
        Self::Sakura,
        Self::Ocean,
        Self::StudioDusk,
    ];
}

impl AsRef<str> for ThemePreset {
    fn as_ref(&self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Paper => "paper",
            Self::Latte => "latte",
            Self::Sakura => "sakura",
            Self::Ocean => "ocean",
            Self::StudioDusk => "studio-dusk",
        }
    }
}

impl From<ThemePreset> for ThemeSwatch {
    fn from(preset: ThemePreset) -> Self {
        match preset {
            ThemePreset::Default => Self {
                id: "default",
                light_bg: [241, 241, 241],
                light_surface: [250, 250, 250],
                light_fg: [25, 25, 25],
                dark_bg: [25, 25, 25],
                dark_surface: [35, 35, 35],
                dark_fg: [236, 236, 236],
                accent: [99, 102, 241],
            },
            ThemePreset::Paper => Self {
                id: "paper",
                light_bg: [248, 244, 236],
                light_surface: [253, 250, 244],
                light_fg: [34, 31, 26],
                dark_bg: [31, 29, 25],
                dark_surface: [42, 39, 34],
                dark_fg: [241, 237, 229],
                accent: [79, 70, 229],
            },
            ThemePreset::Latte => Self {
                id: "latte",
                light_bg: [244, 238, 228],
                light_surface: [251, 247, 240],
                light_fg: [46, 39, 34],
                dark_bg: [34, 30, 28],
                dark_surface: [46, 40, 38],
                dark_fg: [242, 235, 227],
                accent: [124, 58, 237],
            },
            ThemePreset::Sakura => Self {
                id: "sakura",
                light_bg: [251, 242, 244],
                light_surface: [254, 248, 249],
                light_fg: [44, 27, 32],
                dark_bg: [36, 26, 30],
                dark_surface: [48, 36, 41],
                dark_fg: [247, 235, 239],
                accent: [225, 29, 72],
            },
            ThemePreset::Ocean => Self {
                id: "ocean",
                light_bg: [237, 243, 248],
                light_surface: [246, 250, 253],
                light_fg: [22, 34, 46],
                dark_bg: [22, 30, 39],
                dark_surface: [32, 43, 55],
                dark_fg: [232, 240, 248],
                accent: [2, 132, 199],
            },
            ThemePreset::StudioDusk => Self {
                id: "studio-dusk",
                light_bg: [243, 240, 249],
                light_surface: [250, 248, 253],
                light_fg: [33, 26, 46],
                dark_bg: [27, 23, 38],
                dark_surface: [38, 33, 53],
                dark_fg: [239, 235, 248],
                accent: [168, 85, 247],
            },
        }
    }
}

#[vmux_api::ui_state(Default)]
pub struct ThemeUiState {
    pub radius: f32,
    pub locale: String,
    pub catalog: Option<String>,
    pub scheme: ThemeScheme,
    pub preset: ThemePreset,
    pub project_icon: IdenticonVariant,
}

#[cfg(test)]
mod tests {
    use rkyv::rancor;

    use super::*;

    fn relative_luminance([r, g, b]: [u8; 3]) -> f64 {
        let linear = |channel: u8| {
            let s = f64::from(channel) / 255.0;
            if s <= 0.03928 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
    }

    fn contrast_ratio(a: [u8; 3], b: [u8; 3]) -> f64 {
        let la = relative_luminance(a);
        let lb = relative_luminance(b);
        let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn theme_event_rkyv_roundtrip() {
        let original = ThemeUiState {
            radius: 8.0,
            locale: "ja".to_string(),
            catalog: None,
            scheme: ThemeScheme::Light,
            preset: ThemePreset::Paper,
            project_icon: IdenticonVariant::Pixel,
        };
        let bytes = rkyv::to_bytes::<rancor::Error>(&original).expect("serialize");
        let recovered =
            rkyv::from_bytes::<ThemeUiState, rancor::Error>(&bytes).expect("deserialize");
        assert_eq!(original, recovered);
    }

    fn oklch_luminance(l: f64, c: f64, h_deg: f64) -> f64 {
        let h_rad = h_deg.to_radians();
        let a = c * h_rad.cos();
        let b = c * h_rad.sin();
        let l_ = l + 0.396_337_777_4 * a + 0.215_803_757_3 * b;
        let m_ = l - 0.105_561_345_8 * a - 0.063_854_172_8 * b;
        let s_ = l - 0.089_484_177_5 * a - 1.291_485_548_0 * b;
        let l3 = l_.powi(3);
        let m3 = m_.powi(3);
        let s3 = s_.powi(3);
        let r =
            (4.076_741_662_1 * l3 - 3.307_711_591_3 * m3 + 0.230_969_929_2 * s3).clamp(0.0, 1.0);
        let g =
            (-1.268_438_004_6 * l3 + 2.609_757_401_1 * m3 - 0.341_319_396_5 * s3).clamp(0.0, 1.0);
        let bl =
            (-0.004_196_086_3 * l3 - 0.703_418_614_7 * m3 + 1.707_614_701_0 * s3).clamp(0.0, 1.0);
        0.2126 * r + 0.7152 * g + 0.0722 * bl
    }

    fn oklch_contrast(a: (f64, f64, f64), b: (f64, f64, f64)) -> f64 {
        let la = oklch_luminance(a.0, a.1, a.2);
        let lb = oklch_luminance(b.0, b.1, b.2);
        let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn oklch_scale_and_semantic_tokens_meet_wcag_aa_for_all_presets() {
        type PresetSpec = (
            &'static str,
            f64,
            f64,
            f64,
            f64,
            (f64, f64, f64),
            (f64, f64, f64),
        );
        let presets: [PresetSpec; 6] = [
            (
                "default",
                255.0,
                255.0,
                0.003,
                0.003,
                (0.185, 0.003, 255.0),
                (0.945, 0.003, 255.0),
            ),
            (
                "paper",
                72.0,
                65.0,
                0.007,
                0.005,
                (0.47, 0.145, 38.0),
                (0.75, 0.135, 44.0),
            ),
            (
                "latte",
                58.0,
                50.0,
                0.010,
                0.007,
                (0.46, 0.135, 52.0),
                (0.78, 0.13, 62.0),
            ),
            (
                "sakura",
                350.0,
                315.0,
                0.008,
                0.014,
                (0.50, 0.195, 352.0),
                (0.74, 0.165, 352.0),
            ),
            (
                "ocean",
                232.0,
                238.0,
                0.009,
                0.018,
                (0.47, 0.185, 256.0),
                (0.72, 0.155, 248.0),
            ),
            (
                "studio-dusk",
                274.0,
                272.0,
                0.009,
                0.020,
                (0.47, 0.21, 278.0),
                (0.73, 0.17, 282.0),
            ),
        ];
        for (name, light_h, dark_h, light_c, dark_c, light_primary, dark_primary) in presets {
            let light_canvas = (0.958, light_c, light_h);
            let light_card = (0.992, light_c, light_h);
            let light_fg = (0.145, light_c, light_h);
            let light_sec = (0.30, light_c, light_h);
            let light_muted = (0.45, light_c, light_h);
            assert!(
                light_card.0 > light_canvas.0,
                "{name} light card must be lighter (forward) than canvas"
            );
            assert!(
                oklch_contrast((0.99, 0.0, 0.0), light_primary) >= 4.5,
                "{name} light primary button text must meet WCAG AA"
            );
            assert!(
                oklch_contrast(light_fg, light_canvas) >= 7.0,
                "{name} light fg on canvas"
            );
            assert!(
                oklch_contrast(light_fg, light_card) >= 7.0,
                "{name} light fg on card"
            );
            assert!(
                oklch_contrast(light_sec, light_canvas) >= 7.0,
                "{name} light secondary"
            );
            assert!(
                oklch_contrast(light_muted, light_canvas) >= 4.5,
                "{name} light muted on canvas"
            );
            assert!(
                oklch_contrast(light_muted, light_card) >= 4.5,
                "{name} light muted on card"
            );

            let dark_canvas = (0.175, dark_c, dark_h);
            let dark_card = (0.215, dark_c, dark_h);
            let dark_fg = (0.945, dark_c, dark_h);
            let dark_sec = (0.84, dark_c, dark_h);
            let dark_muted = (0.70, dark_c, dark_h);
            assert!(
                dark_card.0 > dark_canvas.0,
                "{name} dark card must be lighter (forward) than canvas"
            );
            assert!(
                oklch_contrast((0.16, 0.01, dark_primary.2), dark_primary) >= 4.5,
                "{name} dark primary button text must meet WCAG AA"
            );
            assert!(oklch_contrast(dark_fg, dark_card) >= 7.0, "{name} dark fg");
            assert!(
                oklch_contrast(dark_sec, dark_card) >= 7.0,
                "{name} dark secondary"
            );
            assert!(
                oklch_contrast(dark_muted, dark_canvas) >= 4.5,
                "{name} dark muted on canvas"
            );
            assert!(
                oklch_contrast(dark_muted, dark_card) >= 4.5,
                "{name} dark muted on card"
            );
        }

        let light_shell = 0.925_f64;
        let light_glass = 0.968_f64;
        let light_glass_hover = 0.986_f64;
        let light_glass_active = 1.0_f64;
        assert!(
            light_glass_active > light_glass_hover
                && light_glass_hover > light_glass
                && light_glass > light_shell,
            "light glass & shell polarity must step lighter = forward"
        );
        let dark_shell = 0.155_f64;
        let dark_glass = 0.27_f64;
        let dark_glass_hover = 0.33_f64;
        let dark_glass_active = 0.38_f64;
        assert!(
            light_shell < 0.958 && dark_shell < 0.175,
            "shell surface must be recessed darker than page canvas in both Light and Dark"
        );
        assert!(
            dark_glass_active > dark_glass_hover
                && dark_glass_hover > dark_glass
                && dark_glass > dark_shell,
            "dark glass & shell polarity must step lighter = forward"
        );

        let light_canvas = (0.958, 0.003, 255.0);
        for (label, fg) in [
            ("light success", (0.48, 0.115, 162.0)),
            ("light info", (0.50, 0.125, 258.0)),
            ("light destructive", (0.52, 0.165, 18.0)),
            ("light warning", (0.51, 0.13, 62.0)),
        ] {
            let ratio = oklch_contrast(fg, light_canvas);
            assert!(ratio >= 4.5, "{label} contrast {ratio:.2} < 4.5");
        }

        let dark_card = (0.215, 0.003, 255.0);
        for (label, fg) in [
            ("dark success", (0.72, 0.125, 162.0)),
            ("dark info", (0.73, 0.12, 256.0)),
            ("dark destructive", (0.66, 0.155, 18.0)),
            ("dark warning", (0.78, 0.125, 72.0)),
        ] {
            let ratio = oklch_contrast(fg, dark_card);
            assert!(ratio >= 4.5, "{label} contrast {ratio:.2} < 4.5");
        }
    }

    #[test]
    fn every_theme_preset_meets_wcag_aa_contrast_in_light_and_dark() {
        for preset in ThemePreset::ALL {
            assert_eq!(preset.as_ref().parse::<ThemePreset>(), Ok(preset));
            let swatch = ThemeSwatch::from(preset);
            let light_bg_ratio = contrast_ratio(swatch.light_fg, swatch.light_bg);
            let light_surface_ratio = contrast_ratio(swatch.light_fg, swatch.light_surface);
            let dark_bg_ratio = contrast_ratio(swatch.dark_fg, swatch.dark_bg);
            let dark_surface_ratio = contrast_ratio(swatch.dark_fg, swatch.dark_surface);
            assert!(
                light_bg_ratio >= 4.5 && light_surface_ratio >= 4.5,
                "light contrast too low for {}: bg={light_bg_ratio:.2}, surface={light_surface_ratio:.2}",
                swatch.id
            );
            assert!(
                dark_bg_ratio >= 4.5 && dark_surface_ratio >= 4.5,
                "dark contrast too low for {}: bg={dark_bg_ratio:.2}, surface={dark_surface_ratio:.2}",
                swatch.id
            );
            for scheme in [ThemeScheme::Light, ThemeScheme::Dark] {
                let tokens = UiThemeTokens::from((preset, scheme));
                assert_eq!(tokens.id, swatch.id);
                assert_eq!(tokens.is_light, matches!(scheme, ThemeScheme::Light));
                assert!(contrast_ratio(tokens.fg, tokens.bg) >= 4.5);
                assert!(contrast_ratio(tokens.fg, tokens.surface) >= 4.5);
                for semantic in [
                    tokens.warning,
                    tokens.success,
                    tokens.destructive,
                    tokens.info,
                ] {
                    assert!(
                        contrast_ratio(semantic, tokens.bg) >= 4.5
                            && contrast_ratio(semantic, tokens.surface) >= 4.5,
                        "semantic contrast too low for {} ({scheme:?})",
                        tokens.id
                    );
                }
            }
        }
    }
}
