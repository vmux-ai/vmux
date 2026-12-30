use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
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

#[derive(Clone, Debug, Default, Component)]
pub struct TerminalColorSchemes(pub Vec<TerminalColorScheme>);
