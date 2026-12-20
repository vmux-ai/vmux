use bevy_ecs::prelude::{Resource, SystemSet};
use serde::{Deserialize, Serialize};
pub use vmux_command::ResolvedLocale;
use vmux_feature::settings::SettingsSection;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LayoutStartupSet {
    Window,
    Store,
    DefaultTab,
    Post,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, Resource)]
pub struct LayoutSettings {
    #[serde(default = "RadiusDefault::value")]
    pub radius: f32,
    #[serde(default)]
    pub window: WindowSettings,
    #[serde(default)]
    pub pane: PaneSettings,
    #[serde(default)]
    pub side_sheet: SideSheetSettings,
    #[serde(default)]
    pub focus_ring: FocusRingSettings,
}

impl Default for LayoutSettings {
    fn default() -> Self {
        Self {
            radius: RadiusDefault::value(),
            window: WindowSettings::default(),
            pane: PaneSettings::default(),
            side_sheet: SideSheetSettings::default(),
            focus_ring: FocusRingSettings::default(),
        }
    }
}

impl SettingsSection for LayoutSettings {
    const KEY: Option<&'static str> = Some("layout");
}

#[derive(Clone, Copy)]
struct RadiusDefault;

impl RadiusDefault {
    fn value() -> f32 {
        8.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Resource)]
pub struct ConfirmCloseSettings {
    pub enabled: bool,
}

impl Default for ConfirmCloseSettings {
    fn default() -> Self {
        Self { enabled: true }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Resource)]
pub struct DefaultShell(pub String);

impl Default for DefaultShell {
    fn default() -> Self {
        Self(std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".to_string()))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Resource)]
pub struct MonospaceFont {
    pub font_family: String,
    pub font_size: f32,
    pub line_height: f32,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct SideSheetSettings {
    #[serde(default = "SideSheetSettings::default_width")]
    pub width: f32,
}

impl SideSheetSettings {
    fn default_width() -> f32 {
        crate::event::SIDE_SHEET_WIDTH_PX
    }
}

impl Default for SideSheetSettings {
    fn default() -> Self {
        Self {
            width: Self::default_width(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct WindowSettings {
    #[serde(default = "WindowSettings::default_padding")]
    pub padding: f32,
}

impl WindowSettings {
    fn default_padding() -> f32 {
        crate::event::WINDOW_PAD_PX
    }

    pub fn pad_top(&self) -> f32 {
        self.padding
    }

    pub fn pad_right(&self) -> f32 {
        self.padding
    }

    pub fn pad_bottom(&self) -> f32 {
        self.padding
    }

    pub fn pad_left(&self) -> f32 {
        self.padding
    }
}

impl Default for WindowSettings {
    fn default() -> Self {
        Self {
            padding: Self::default_padding(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct FocusRingColor {
    pub r: f32,
    pub g: f32,
    pub b: f32,
}

impl Default for FocusRingColor {
    fn default() -> Self {
        Self {
            r: 0.45,
            g: 0.52,
            b: 0.72,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct FocusRingSettings {
    #[serde(default = "FocusRingSettings::default_width")]
    pub width: f32,
    #[serde(default = "FocusRingSettings::default_color")]
    pub color: FocusRingColor,
}

impl FocusRingSettings {
    fn default_width() -> f32 {
        1.5
    }

    fn default_color() -> FocusRingColor {
        FocusRingColor::default()
    }
}

impl Default for FocusRingSettings {
    fn default() -> Self {
        Self {
            width: Self::default_width(),
            color: Self::default_color(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct PaneSettings {
    #[serde(default = "PaneSettings::default_gap")]
    pub gap: f32,
    #[serde(default = "PaneSettings::default_focus_follows_mouse")]
    pub focus_follows_mouse: bool,
}

impl PaneSettings {
    fn default_gap() -> f32 {
        crate::PANE_GAP_PX
    }

    fn default_focus_follows_mouse() -> bool {
        true
    }
}

impl Default for PaneSettings {
    fn default() -> Self {
        Self {
            gap: Self::default_gap(),
            focus_follows_mouse: Self::default_focus_follows_mouse(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::LayoutSettings;

    #[test]
    fn layout_settings_default_matches_deserialized_radius() {
        let default = LayoutSettings::default();
        let deserialized: LayoutSettings = serde_json::from_str("{}").expect("empty object parses");
        assert_eq!(default.radius, 8.0);
        assert_eq!(default, deserialized);
    }
}
