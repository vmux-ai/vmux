use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use serde::{Deserialize, Serialize};
use tracing::warn;
use vmux_api::terminal::{AnsiPalette, RgbColor};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalColorScheme {
    pub name: String,
    #[serde(default)]
    pub light: Option<String>,
    #[serde(default)]
    pub dark: Option<String>,
    pub foreground: RgbColor,
    pub background: RgbColor,
    pub cursor: RgbColor,
    pub ansi: AnsiPalette,
}

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct TerminalColorSchemeRon {
    name: String,
    #[serde(default)]
    light: Option<String>,
    #[serde(default)]
    dark: Option<String>,
    foreground: [u8; 3],
    background: [u8; 3],
    cursor: [u8; 3],
    ansi: [[u8; 3]; 16],
}

impl From<TerminalColorSchemeRon> for TerminalColorScheme {
    fn from(value: TerminalColorSchemeRon) -> Self {
        Self {
            name: value.name,
            light: value.light,
            dark: value.dark,
            foreground: value.foreground.into(),
            background: value.background.into(),
            cursor: value.cursor.into(),
            ansi: value.ansi.into(),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
pub(crate) struct TerminalColorSchemesManifest {
    #[serde(default)]
    pub(crate) terminal_color_schemes: Vec<TerminalColorSchemeRon>,
}

#[derive(Clone, Debug, Default, Resource)]
pub struct TerminalColorSchemes(pub Vec<TerminalColorScheme>);

#[derive(SystemParam)]
pub struct TerminalPaletteLookup<'w> {
    pub schemes: Option<Res<'w, TerminalColorSchemes>>,
}

impl TerminalPaletteLookup<'_> {
    pub fn resolve(
        &self,
        name: &str,
        custom_themes: &[TerminalColorScheme],
    ) -> Option<TerminalColorScheme> {
        let schemes = self.schemes.as_deref()?;
        if let Some(theme) = custom_themes.iter().find(|theme| theme.name == name) {
            return Some(theme.clone());
        }
        if let Some(theme) = schemes.0.iter().find(|theme| theme.name == name) {
            return Some(theme.clone());
        }
        warn!("unknown terminal color scheme {name}; using the first registered scheme");
        schemes.0.first().cloned()
    }

    pub fn for_appearance(
        &self,
        scheme: TerminalColorScheme,
        dark: bool,
        custom_themes: &[TerminalColorScheme],
    ) -> TerminalColorScheme {
        let counterpart = match dark {
            true => scheme.dark.as_deref(),
            false => scheme.light.as_deref(),
        };
        let Some(counterpart) = counterpart else {
            return scheme;
        };
        self.resolve(counterpart, custom_themes).unwrap_or(scheme)
    }
}
