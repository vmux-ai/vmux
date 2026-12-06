use serde::{Deserialize, Serialize};
use std::str::FromStr;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct BrowserSettings {
    #[serde(default)]
    pub startup_url: String,
    #[serde(default = "BrowserSettings::default_search_engine")]
    pub search_engine: String,
    #[serde(default)]
    pub bookmarks: Vec<String>,
    #[serde(default)]
    pub bookmark_folders: Vec<BookmarkFolderSettings>,
}

impl BrowserSettings {
    pub(super) fn default_search_engine() -> String {
        "google".to_string()
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct BookmarkFolderSettings {
    pub name: String,
    #[serde(default)]
    pub smart: Option<vmux_api::bookmark::SmartBookmarkFolder>,
}

impl Default for BrowserSettings {
    fn default() -> Self {
        Self {
            startup_url: String::new(),
            search_engine: Self::default_search_engine(),
            bookmarks: Vec::new(),
            bookmark_folders: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct TerminalSettings {
    #[serde(default)]
    pub shell: Option<String>,
    #[serde(default)]
    pub font_family: Option<String>,
    #[serde(default = "TerminalSettings::default_theme_name")]
    pub default_theme: String,
    #[serde(default)]
    pub themes: Vec<TerminalTheme>,
    #[serde(default)]
    pub custom_themes: Vec<crate::themes::TerminalColorScheme>,
    #[serde(default = "TerminalSettings::default_confirm_close")]
    pub confirm_close: bool,
    #[serde(default)]
    pub startup_dir: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Default)]
pub(super) struct PartialTerminalSettings {
    #[serde(
        default,
        deserialize_with = "PartialTerminalSettings::deserialize_present"
    )]
    pub(super) shell: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "PartialTerminalSettings::deserialize_present"
    )]
    pub(super) font_family: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "PartialTerminalSettings::deserialize_present"
    )]
    pub(super) default_theme: Option<String>,
    #[serde(
        default,
        deserialize_with = "PartialTerminalSettings::deserialize_present"
    )]
    pub(super) themes: Option<Vec<TerminalTheme>>,
    #[serde(
        default,
        deserialize_with = "PartialTerminalSettings::deserialize_present"
    )]
    pub(super) custom_themes: Option<Vec<crate::themes::TerminalColorScheme>>,
    #[serde(
        default,
        deserialize_with = "PartialTerminalSettings::deserialize_present"
    )]
    pub(super) confirm_close: Option<bool>,
    #[serde(
        default,
        deserialize_with = "PartialTerminalSettings::deserialize_present"
    )]
    pub(super) startup_dir: Option<Option<String>>,
}

impl PartialTerminalSettings {
    fn deserialize_present<'de, T, D>(deserializer: D) -> Result<Option<T>, D::Error>
    where
        T: Deserialize<'de>,
        D: serde::Deserializer<'de>,
    {
        T::deserialize(deserializer).map(Some)
    }

    pub(super) fn apply_to(&self, target: &mut Option<TerminalSettings>) {
        let settings = target.get_or_insert_with(TerminalSettings::default);
        if let Some(shell) = &self.shell {
            settings.shell.clone_from(shell);
        }
        if let Some(font_family) = &self.font_family {
            settings.font_family.clone_from(font_family);
        }
        if let Some(default_theme) = &self.default_theme {
            settings.default_theme.clone_from(default_theme);
        }
        if let Some(themes) = &self.themes {
            settings.themes.clone_from(themes);
        }
        if let Some(custom_themes) = &self.custom_themes {
            settings.custom_themes.clone_from(custom_themes);
        }
        if let Some(confirm_close) = self.confirm_close {
            settings.confirm_close = confirm_close;
        }
        if let Some(startup_dir) = &self.startup_dir {
            settings.startup_dir.clone_from(startup_dir);
        }
    }
}

impl Default for TerminalSettings {
    fn default() -> Self {
        Self {
            shell: None,
            font_family: None,
            default_theme: Self::default_theme_name(),
            themes: Vec::new(),
            custom_themes: Vec::new(),
            confirm_close: Self::default_confirm_close(),
            startup_dir: None,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct TerminalTheme {
    pub name: String,
    #[serde(default = "TerminalTheme::default_color_scheme")]
    pub color_scheme: String,
    #[serde(default = "TerminalTheme::default_font_family")]
    pub font_family: String,
    #[serde(default = "TerminalTheme::default_font_size")]
    pub font_size: f32,
    #[serde(default = "TerminalTheme::default_line_height")]
    pub line_height: f32,
    #[serde(default = "TerminalTheme::default_padding")]
    pub padding: f32,
    #[serde(
        default = "TerminalTheme::default_cursor_style",
        deserialize_with = "TerminalTheme::deserialize_cursor_style",
        serialize_with = "TerminalTheme::serialize_cursor_style"
    )]
    pub cursor_style: vmux_api::terminal::CursorStyle,
    #[serde(default = "TerminalTheme::default_cursor_blink")]
    pub cursor_blink: bool,
    #[serde(default = "TerminalTheme::default_shell")]
    pub shell: String,
}

impl TerminalTheme {
    pub fn default_shell() -> String {
        std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".to_string())
    }

    pub(super) fn default_color_scheme() -> String {
        "github-dark".to_string()
    }

    pub(super) fn default_font_size() -> f32 {
        14.0
    }

    pub(super) fn default_line_height() -> f32 {
        1.2
    }

    pub(super) fn default_padding() -> f32 {
        4.0
    }

    pub(super) fn default_cursor_style() -> vmux_api::terminal::CursorStyle {
        vmux_api::terminal::CursorStyle::Block
    }

    fn deserialize_cursor_style<'de, D>(
        deserializer: D,
    ) -> Result<vmux_api::terminal::CursorStyle, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        vmux_api::terminal::CursorStyle::from_str(&value).map_err(serde::de::Error::custom)
    }

    fn serialize_cursor_style<S>(
        style: &vmux_api::terminal::CursorStyle,
        serializer: S,
    ) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(style.as_str())
    }

    pub(super) fn default_cursor_blink() -> bool {
        true
    }

    pub(super) fn default_font_family() -> String {
        String::new()
    }
}

impl TerminalSettings {
    fn default_confirm_close() -> bool {
        true
    }

    fn default_theme_name() -> String {
        "default".to_string()
    }

    pub fn resolve_theme(&self, name: &str) -> TerminalTheme {
        if let Some(t) = self.themes.iter().find(|t| t.name == name) {
            return t.clone();
        }
        TerminalTheme {
            name: name.to_string(),
            color_scheme: TerminalTheme::default_color_scheme(),
            font_family: self
                .font_family
                .clone()
                .unwrap_or_else(TerminalTheme::default_font_family),
            font_size: TerminalTheme::default_font_size(),
            line_height: TerminalTheme::default_line_height(),
            padding: TerminalTheme::default_padding(),
            cursor_style: TerminalTheme::default_cursor_style(),
            cursor_blink: TerminalTheme::default_cursor_blink(),
            shell: self
                .shell
                .clone()
                .unwrap_or_else(TerminalTheme::default_shell),
        }
    }
}
