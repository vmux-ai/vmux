use serde::Serialize;

use super::{AppSettings, EditorSettings, TerminalSettings, TerminalTheme};

pub struct AppSettingsSparse<'a>(pub &'a AppSettings);

impl AppSettingsSparse<'_> {
    fn section_ron<T: Serialize>(value: &T) -> Result<String, String> {
        ron::ser::to_string_pretty(value, ron::ser::PrettyConfig::default())
            .map_err(|e| format!("RON serialize failed: {e}"))
    }

    fn leaf_ron<T: Serialize>(value: &T) -> Result<String, String> {
        ron::ser::to_string(value).map_err(|e| format!("RON serialize failed: {e}"))
    }

    pub fn sparse_with_defaults(&self, defaults: &AppSettings) -> Result<String, String> {
        let cur =
            serde_json::to_value(self.0).map_err(|e| format!("settings to JSON failed: {e}"))?;
        let def =
            serde_json::to_value(defaults).map_err(|e| format!("settings to JSON failed: {e}"))?;
        let differs = |key: &str| cur.get(key) != def.get(key);
        let mut parts: Vec<String> = Vec::new();
        if differs("browser") {
            parts.push(format!(
                "    browser: {},",
                Self::section_ron(&self.0.browser)?
            ));
        }
        if differs("layout") {
            parts.push(format!(
                "    layout: {},",
                Self::section_ron(&self.0.layout)?
            ));
        }
        if differs("shortcuts") {
            parts.push(format!(
                "    shortcuts: {},",
                Self::section_ron(&self.0.shortcuts)?
            ));
        }
        if differs("terminal") {
            let terminal_ron = match &self.0.terminal {
                Some(terminal) => terminal.sparse_ron(defaults.terminal.as_ref())?,
                None => Self::section_ron(&self.0.terminal)?,
            };
            parts.push(format!("    terminal: {terminal_ron},"));
        }
        if differs("auto_update") {
            parts.push(format!(
                "    auto_update: {},",
                Self::section_ron(&self.0.auto_update)?
            ));
        }
        if differs("update_channel") {
            parts.push(format!(
                "    update_channel: {},",
                Self::section_ron(&self.0.update_channel)?
            ));
        }
        if differs("agent") {
            parts.push(format!("    agent: {},", Self::section_ron(&self.0.agent)?));
        }
        if differs("spaces") {
            parts.push(format!(
                "    spaces: {},",
                Self::section_ron(&self.0.spaces)?
            ));
        }
        if differs("projects") {
            parts.push(format!(
                "    projects: {},",
                Self::section_ron(&self.0.projects)?
            ));
        }
        if differs("recording") {
            parts.push(format!(
                "    recording: {},",
                Self::section_ron(&self.0.recording)?
            ));
        }
        if differs("editor") {
            parts.push(format!(
                "    editor: {},",
                self.0.editor.sparse_ron(&defaults.editor)?
            ));
        }
        if differs("appearance") {
            parts.push(format!(
                "    appearance: {},",
                Self::section_ron(&self.0.appearance)?
            ));
        }
        if parts.is_empty() {
            return Ok("()\n".to_string());
        }
        Ok(format!("(\n{}\n)\n", parts.join("\n")))
    }
}

impl EditorSettings {
    fn sparse_ron(&self, def: &EditorSettings) -> Result<String, String> {
        let cur_json =
            serde_json::to_value(self).map_err(|e| format!("settings to JSON failed: {e}"))?;
        let def_json =
            serde_json::to_value(def).map_err(|e| format!("settings to JSON failed: {e}"))?;
        let differs = |key: &str| cur_json.get(key) != def_json.get(key);
        let mut fields = Vec::new();
        if differs("keymap") {
            fields.push(format!(
                "keymap: {}",
                AppSettingsSparse::leaf_ron(&self.keymap)?
            ));
        }
        if differs("word_wrap") {
            fields.push(format!(
                "word_wrap: {}",
                AppSettingsSparse::leaf_ron(&self.word_wrap)?
            ));
        }
        if differs("word_wrap_column") {
            fields.push(format!(
                "word_wrap_column: {}",
                AppSettingsSparse::leaf_ron(&self.word_wrap_column)?
            ));
        }
        if differs("lsp") {
            fields.push(format!("lsp: {}", AppSettingsSparse::leaf_ron(&self.lsp)?));
        }
        if differs("explorer") {
            fields.push(format!(
                "explorer: {}",
                AppSettingsSparse::leaf_ron(&self.explorer)?
            ));
        }
        if differs("leader") {
            fields.push(format!(
                "leader: {}",
                AppSettingsSparse::leaf_ron(&self.leader)?
            ));
        }
        if differs("mappings") {
            fields.push(format!(
                "mappings: {}",
                AppSettingsSparse::leaf_ron(&self.mappings)?
            ));
        }
        Ok(format!("({})", fields.join(", ")))
    }
}

impl TerminalSettings {
    fn sparse_ron(&self, default: Option<&TerminalSettings>) -> Result<String, String> {
        let fallback;
        let def = match default {
            Some(d) => d,
            None => {
                fallback = TerminalSettings::default();
                &fallback
            }
        };
        let cur_json =
            serde_json::to_value(self).map_err(|e| format!("settings to JSON failed: {e}"))?;
        let def_json =
            serde_json::to_value(def).map_err(|e| format!("settings to JSON failed: {e}"))?;
        let differs = |key: &str| cur_json.get(key) != def_json.get(key);
        let mut fields: Vec<String> = Vec::new();
        if differs("shell") {
            fields.push(format!(
                "shell: {}",
                AppSettingsSparse::leaf_ron(&self.shell)?
            ));
        }
        if differs("font_family") {
            fields.push(format!(
                "font_family: {}",
                AppSettingsSparse::leaf_ron(&self.font_family)?
            ));
        }
        if differs("font_size") {
            fields.push(format!(
                "font_size: {}",
                AppSettingsSparse::leaf_ron(&self.font_size)?
            ));
        }
        if differs("line_height") {
            fields.push(format!(
                "line_height: {}",
                AppSettingsSparse::leaf_ron(&self.line_height)?
            ));
        }
        if differs("padding") {
            fields.push(format!(
                "padding: {}",
                AppSettingsSparse::leaf_ron(&self.padding)?
            ));
        }
        if differs("cursor_style") {
            fields.push(format!(
                "cursor_style: {}",
                AppSettingsSparse::leaf_ron(&self.cursor_style.as_str())?
            ));
        }
        if differs("cursor_blink") {
            fields.push(format!(
                "cursor_blink: {}",
                AppSettingsSparse::leaf_ron(&self.cursor_blink)?
            ));
        }
        if differs("default_theme") {
            fields.push(format!(
                "default_theme: {}",
                AppSettingsSparse::leaf_ron(&self.default_theme)?
            ));
        }
        if differs("themes") {
            fields.push(format!(
                "themes: {}",
                TerminalTheme::sparse_list_ron(&self.themes, &def.themes)?
            ));
        }
        if differs("custom_themes") {
            fields.push(format!(
                "custom_themes: {}",
                AppSettingsSparse::leaf_ron(&self.custom_themes)?
            ));
        }
        if differs("confirm_close") {
            fields.push(format!(
                "confirm_close: {}",
                AppSettingsSparse::leaf_ron(&self.confirm_close)?
            ));
        }
        if differs("startup_dir") {
            fields.push(format!(
                "startup_dir: {}",
                AppSettingsSparse::leaf_ron(&self.startup_dir)?
            ));
        }
        Ok(format!("({})", fields.join(", ")))
    }
}

impl TerminalTheme {
    fn sparse_list_ron(cur: &[TerminalTheme], default: &[TerminalTheme]) -> Result<String, String> {
        let mut items: Vec<String> = Vec::new();
        for theme in cur {
            let base = default.iter().find(|d| d.name == theme.name);
            items.push(theme.sparse_ron(base)?);
        }
        Ok(format!("[{}]", items.join(", ")))
    }

    fn sparse_ron(&self, base: Option<&TerminalTheme>) -> Result<String, String> {
        let mut fields: Vec<String> = vec![format!(
            "name: {}",
            AppSettingsSparse::leaf_ron(&self.name)?
        )];
        if self.color_scheme
            != base
                .map(|b| b.color_scheme.clone())
                .unwrap_or_else(Self::default_color_scheme)
        {
            fields.push(format!(
                "color_scheme: {}",
                AppSettingsSparse::leaf_ron(&self.color_scheme)?
            ));
        }
        if self.font_family
            != base
                .map(|b| b.font_family.clone())
                .unwrap_or_else(Self::default_font_family)
        {
            fields.push(format!(
                "font_family: {}",
                AppSettingsSparse::leaf_ron(&self.font_family)?
            ));
        }
        if self.font_size
            != base
                .map(|b| b.font_size)
                .unwrap_or_else(Self::default_font_size)
        {
            fields.push(format!(
                "font_size: {}",
                AppSettingsSparse::leaf_ron(&self.font_size)?
            ));
        }
        if self.line_height
            != base
                .map(|b| b.line_height)
                .unwrap_or_else(Self::default_line_height)
        {
            fields.push(format!(
                "line_height: {}",
                AppSettingsSparse::leaf_ron(&self.line_height)?
            ));
        }
        if self.padding
            != base
                .map(|b| b.padding)
                .unwrap_or_else(Self::default_padding)
        {
            fields.push(format!(
                "padding: {}",
                AppSettingsSparse::leaf_ron(&self.padding)?
            ));
        }
        if self.cursor_style
            != base
                .map(|b| b.cursor_style)
                .unwrap_or_else(Self::default_cursor_style)
        {
            fields.push(format!(
                "cursor_style: {}",
                AppSettingsSparse::leaf_ron(&self.cursor_style.as_str())?
            ));
        }
        if self.cursor_blink
            != base
                .map(|b| b.cursor_blink)
                .unwrap_or_else(Self::default_cursor_blink)
        {
            fields.push(format!(
                "cursor_blink: {}",
                AppSettingsSparse::leaf_ron(&self.cursor_blink)?
            ));
        }
        if self.shell
            != base
                .map(|b| b.shell.clone())
                .unwrap_or_else(Self::default_shell)
        {
            fields.push(format!(
                "shell: {}",
                AppSettingsSparse::leaf_ron(&self.shell)?
            ));
        }
        Ok(format!("({})", fields.join(", ")))
    }
}
