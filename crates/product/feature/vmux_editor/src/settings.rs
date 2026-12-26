use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
#[cfg(feature = "host")]
use vmux_feature::settings::SettingsSection;

pub const EXPLORER_DEFAULT_WIDTH: u32 = vmux_api::editor::TreeWidth::DEFAULT;
pub const EXPLORER_MIN_WIDTH: u32 = vmux_api::editor::TreeWidth::MIN;
pub const EXPLORER_MAX_WIDTH: u32 = vmux_api::editor::TreeWidth::MAX;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "host", derive(bevy_ecs::prelude::Component))]
#[serde(default)]
pub struct EditorSettings {
    pub keymap: vmux_api::editor::KeymapKind,
    pub word_wrap: vmux_api::editor::WordWrap,
    pub word_wrap_column: u16,
    pub lsp: LspSettings,
    pub explorer: ExplorerSettings,
    pub leader: String,
    pub mappings: Vec<vmux_api::editor::KeyMapping>,
}

impl Default for EditorSettings {
    fn default() -> Self {
        Self {
            keymap: vmux_api::editor::KeymapKind::default(),
            word_wrap: vmux_api::editor::WordWrap::default(),
            word_wrap_column: 80,
            lsp: LspSettings::default(),
            explorer: ExplorerSettings::default(),
            leader: " ".to_string(),
            mappings: Vec::new(),
        }
    }
}

#[cfg(feature = "host")]
impl SettingsSection for EditorSettings {
    const KEY: Option<&'static str> = Some("editor");

    fn sparse_ron_entries(
        &self,
        default: &Self,
    ) -> Result<Vec<(String, String)>, vmux_feature::settings::SettingsError> {
        let cur_json = serde_json::to_value(self).map_err(|error| {
            vmux_feature::settings::SettingsError::JsonCodecFailed(error.to_string())
        })?;
        let def_json = serde_json::to_value(default).map_err(|error| {
            vmux_feature::settings::SettingsError::JsonCodecFailed(error.to_string())
        })?;
        if cur_json == def_json {
            return Ok(Vec::new());
        }
        let mut fields = Vec::new();
        let pairs: [(&str, Result<String, ron::Error>); 7] = [
            ("keymap", ron::ser::to_string(&self.keymap)),
            ("word_wrap", ron::ser::to_string(&self.word_wrap)),
            (
                "word_wrap_column",
                ron::ser::to_string(&self.word_wrap_column),
            ),
            ("lsp", ron::ser::to_string(&self.lsp)),
            ("explorer", ron::ser::to_string(&self.explorer)),
            ("leader", ron::ser::to_string(&self.leader)),
            ("mappings", ron::ser::to_string(&self.mappings)),
        ];
        for (key, encoded) in pairs {
            if cur_json.get(key) != def_json.get(key) {
                let encoded = encoded.map_err(|error| {
                    vmux_feature::settings::SettingsError::RonSerializeFailed(error.to_string())
                })?;
                fields.push(format!("{key}: {encoded}"));
            }
        }
        Ok(vec![(
            "editor".to_string(),
            format!("({})", fields.join(", ")),
        )])
    }

    fn is_restricted_agent_path(path: &str) -> bool {
        path == "editor" || path.starts_with("editor.lsp")
    }

    fn restricted_agent_update(&self, after: &Self) -> bool {
        self.lsp != after.lsp
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct ExplorerSettings {
    #[serde(default)]
    pub visible: Option<bool>,
    #[serde(default)]
    pub width: Option<u32>,
}

impl ExplorerSettings {
    pub fn visible(&self) -> bool {
        self.visible.unwrap_or(false)
    }

    pub fn width(&self) -> u32 {
        self.width
            .unwrap_or(EXPLORER_DEFAULT_WIDTH)
            .clamp(EXPLORER_MIN_WIDTH, EXPLORER_MAX_WIDTH)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct LspSettings {
    #[serde(default)]
    pub servers: BTreeMap<String, LspServerOverride>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct LspServerOverride {
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    pub language_id: String,
    #[serde(default)]
    pub root_markers: Vec<String>,
}

#[cfg(all(test, feature = "host"))]
mod tests {
    use super::*;
    use vmux_api::editor::{KeymapKind, WordWrap};
    use vmux_feature::settings::RawRonFields;

    #[test]
    fn partial_editor_ron_applies_keymap_word_wrap_and_clamps_explorer_width() {
        let mut settings = EditorSettings::default();
        let raw = r#"(
            editor: (
                keymap: vim,
                word_wrap: wordWrapColumn,
                word_wrap_column: 100,
                explorer: (width: 9999),
            ),
        )"#;
        let fields = RawRonFields::try_from(raw).unwrap();
        settings.apply_ron(&fields.0).unwrap();
        assert_eq!(settings.keymap, KeymapKind::Vim);
        assert_eq!(settings.word_wrap, WordWrap::WordWrapColumn);
        assert_eq!(settings.word_wrap_column, 100);
        assert_eq!(settings.explorer.width(), EXPLORER_MAX_WIDTH);
    }

    #[test]
    fn editor_lsp_path_is_restricted_for_agents() {
        assert!(EditorSettings::is_restricted_agent_path("editor.lsp"));
        assert!(EditorSettings::is_restricted_agent_path(
            "editor.lsp.servers"
        ));
        assert!(!EditorSettings::is_restricted_agent_path("editor.keymap"));
    }
}
