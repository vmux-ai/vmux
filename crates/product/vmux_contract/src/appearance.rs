#[cfg(feature = "contracts")]
use bevy_ecs::prelude::Component;
#[cfg(feature = "contracts")]
use vmux_api::avatar::IdenticonVariant;
pub use vmux_ecs::appearance::{
    ColorScheme, ColorSchemeChanged, ResolvedColorScheme, ResolvedScheme,
};

#[cfg(feature = "contracts")]
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct AppearanceState {
    pub mode: ColorScheme,
    pub preset: String,
    pub project_icon: IdenticonVariant,
    pub locale: String,
}

#[cfg(feature = "contracts")]
impl Default for AppearanceState {
    fn default() -> Self {
        Self {
            mode: ColorScheme::Device,
            preset: "default".to_string(),
            project_icon: IdenticonVariant::Marble,
            locale: "system".to_string(),
        }
    }
}
