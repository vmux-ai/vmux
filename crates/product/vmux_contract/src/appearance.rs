use bevy_ecs::prelude::{Component, Message};
use serde::{Deserialize, Serialize};
#[cfg(feature = "contracts")]
use vmux_api::avatar::IdenticonVariant;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorScheme {
    Light,
    Dark,
    #[default]
    Device,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResolvedScheme {
    Light,
    Dark,
}

impl ResolvedScheme {
    pub fn resolve(mode: ColorScheme, system: Option<Self>) -> Self {
        match mode {
            ColorScheme::Light => Self::Light,
            ColorScheme::Dark => Self::Dark,
            ColorScheme::Device => system.unwrap_or(Self::Dark),
        }
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResolvedColorScheme(pub ResolvedScheme);

impl Default for ResolvedColorScheme {
    fn default() -> Self {
        Self(ResolvedScheme::Dark)
    }
}

#[derive(Message, Clone, Copy, Debug)]
pub struct ColorSchemeChanged(pub ResolvedScheme);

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
