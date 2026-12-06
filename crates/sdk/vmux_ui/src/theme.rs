#[vmux_api::contract(Copy, Eq, Default)]
pub enum ThemeScheme {
    Light,
    #[default]
    Dark,
}

impl ThemeScheme {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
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

impl ThemePreset {
    pub const ALL: [Self; 6] = [
        Self::Default,
        Self::Paper,
        Self::Latte,
        Self::Sakura,
        Self::Ocean,
        Self::StudioDusk,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Paper => "paper",
            Self::Latte => "latte",
            Self::Sakura => "sakura",
            Self::Ocean => "ocean",
            Self::StudioDusk => "studio-dusk",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "default" => Some(Self::Default),
            "paper" => Some(Self::Paper),
            "latte" => Some(Self::Latte),
            "sakura" => Some(Self::Sakura),
            "ocean" => Some(Self::Ocean),
            "studio-dusk" => Some(Self::StudioDusk),
            _ => None,
        }
    }

    pub fn swatch(self) -> ThemeSwatch {
        match self {
            Self::Default => ThemeSwatch {
                id: "default",
                light_bg: [241, 241, 241],
                light_surface: [250, 250, 250],
                light_fg: [25, 25, 25],
                dark_bg: [25, 25, 25],
                dark_surface: [35, 35, 35],
                dark_fg: [236, 236, 236],
                accent: [99, 102, 241],
            },
            Self::Paper => ThemeSwatch {
                id: "paper",
                light_bg: [248, 244, 236],
                light_surface: [253, 250, 244],
                light_fg: [34, 31, 26],
                dark_bg: [31, 29, 25],
                dark_surface: [42, 39, 34],
                dark_fg: [241, 237, 229],
                accent: [79, 70, 229],
            },
            Self::Latte => ThemeSwatch {
                id: "latte",
                light_bg: [244, 238, 228],
                light_surface: [251, 247, 240],
                light_fg: [46, 39, 34],
                dark_bg: [34, 30, 28],
                dark_surface: [46, 40, 38],
                dark_fg: [242, 235, 227],
                accent: [124, 58, 237],
            },
            Self::Sakura => ThemeSwatch {
                id: "sakura",
                light_bg: [251, 242, 244],
                light_surface: [254, 248, 249],
                light_fg: [44, 27, 32],
                dark_bg: [36, 26, 30],
                dark_surface: [48, 36, 41],
                dark_fg: [247, 235, 239],
                accent: [225, 29, 72],
            },
            Self::Ocean => ThemeSwatch {
                id: "ocean",
                light_bg: [237, 243, 248],
                light_surface: [246, 250, 253],
                light_fg: [22, 34, 46],
                dark_bg: [22, 30, 39],
                dark_surface: [32, 43, 55],
                dark_fg: [232, 240, 248],
                accent: [2, 132, 199],
            },
            Self::StudioDusk => ThemeSwatch {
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
    pub project_icon: vmux_api::avatar::IdenticonVariant,
}

#[cfg(test)]
mod tests {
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
            project_icon: vmux_api::avatar::IdenticonVariant::Pixel,
        };
        let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&original).expect("serialize");
        let recovered =
            rkyv::from_bytes::<ThemeUiState, rkyv::rancor::Error>(&bytes).expect("deserialize");
        assert_eq!(original, recovered);
    }

    #[test]
    fn every_theme_preset_meets_wcag_aa_contrast_in_light_and_dark() {
        for preset in ThemePreset::ALL {
            assert_eq!(ThemePreset::from_id(preset.as_str()), Some(preset));
            let swatch = preset.swatch();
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
        }
    }
}
