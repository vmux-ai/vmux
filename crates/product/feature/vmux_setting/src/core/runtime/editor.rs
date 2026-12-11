use super::persistence::PartialAppSettings;
use crate::state::{EXPLORER_DEFAULT_WIDTH, EXPLORER_MAX_WIDTH, EXPLORER_MIN_WIDTH};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorScheme {
    Light,
    Dark,
    #[default]
    Device,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct AppearanceSettings {
    #[serde(default)]
    pub mode: ColorScheme,
    #[serde(default)]
    pub preset: vmux_ui::theme::ThemePreset,
    #[serde(default)]
    pub project_icon: vmux_api::avatar::IdenticonVariant,
    #[serde(default = "AppearanceSettings::default_locale")]
    pub locale: String,
}

impl Default for AppearanceSettings {
    fn default() -> Self {
        Self {
            mode: ColorScheme::Device,
            preset: vmux_ui::theme::ThemePreset::Default,
            project_icon: vmux_api::avatar::IdenticonVariant::Marble,
            locale: Self::default_locale(),
        }
    }
}

impl AppearanceSettings {
    fn default_locale() -> String {
        "system".to_string()
    }

    pub fn from_disk() -> Self {
        let path = vmux_ecs::profile::ProfilePaths::current().settings();
        vmux_path::BoundedFile::read_following_symlinks_to_string(&path, 4 * 1024 * 1024)
            .map_or_else(|_| Self::default(), |source| Self::parse_ron(&source))
    }

    pub(crate) fn parse_ron(source: &str) -> Self {
        ron::Options::default()
            .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
            .from_str::<PartialAppSettings>(source)
            .ok()
            .and_then(|settings| settings.appearance)
            .unwrap_or_default()
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct EditorSettings {
    #[serde(default)]
    pub keymap: vmux_api::editor::KeymapKind,
    #[serde(default)]
    pub word_wrap: vmux_api::editor::WordWrap,
    #[serde(default = "EditorSettings::default_word_wrap_column")]
    pub word_wrap_column: u16,
    #[serde(default)]
    pub lsp: LspSettings,
    #[serde(default)]
    pub explorer: ExplorerSettings,
    #[serde(default = "EditorSettings::default_leader")]
    pub leader: String,
    #[serde(default)]
    pub mappings: Vec<vmux_api::editor::KeyMapping>,
}

impl EditorSettings {
    fn default_leader() -> String {
        " ".to_string()
    }

    fn default_word_wrap_column() -> u16 {
        80
    }
}

impl Default for EditorSettings {
    fn default() -> Self {
        Self {
            keymap: vmux_api::editor::KeymapKind::default(),
            word_wrap: vmux_api::editor::WordWrap::default(),
            word_wrap_column: Self::default_word_wrap_column(),
            lsp: LspSettings::default(),
            explorer: ExplorerSettings::default(),
            leader: Self::default_leader(),
            mappings: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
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

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct LspSettings {
    #[serde(default)]
    pub servers: std::collections::BTreeMap<String, LspServerOverride>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct LspServerOverride {
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    pub language_id: String,
    #[serde(default)]
    pub root_markers: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct RecordingSettings {
    #[serde(default)]
    pub output_dir: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ShortcutSettings {
    #[serde(default = "ShortcutSettings::default_leader")]
    pub leader: KeyComboDef,
    #[serde(default = "ShortcutSettings::default_chord_timeout_ms")]
    pub chord_timeout_ms: u64,
    #[serde(default)]
    pub bindings: Vec<ShortcutEntry>,
}

impl ShortcutSettings {
    fn default_leader() -> KeyComboDef {
        KeyComboDef {
            key: "b".to_string(),
            ctrl: true,
            shift: false,
            alt: false,
            super_key: false,
        }
    }

    fn default_chord_timeout_ms() -> u64 {
        1000
    }
}

impl Default for ShortcutSettings {
    fn default() -> Self {
        Self {
            leader: Self::default_leader(),
            chord_timeout_ms: Self::default_chord_timeout_ms(),
            bindings: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ShortcutEntry {
    pub command: String,
    pub binding: ShortcutDef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub enum ShortcutDef {
    Direct(KeyComboDef),
    Chord(KeyComboDef, KeyComboDef),
    Leader(KeyComboDef),
}

impl ShortcutDef {
    pub fn to_shortcut(&self) -> Option<vmux_command::Shortcut> {
        match self {
            ShortcutDef::Direct(combo) => {
                Some(vmux_command::Shortcut::Direct(combo.to_key_combo()?))
            }
            ShortcutDef::Chord(prefix, second) => Some(vmux_command::Shortcut::Chord(
                prefix.to_key_combo()?,
                second.to_key_combo()?,
            )),
            ShortcutDef::Leader(_second) => None,
        }
    }

    pub fn to_shortcut_with_leader(
        &self,
        leader: &vmux_command::KeyCombo,
    ) -> Option<vmux_command::Shortcut> {
        match self {
            ShortcutDef::Direct(combo) => {
                Some(vmux_command::Shortcut::Direct(combo.to_key_combo()?))
            }
            ShortcutDef::Chord(prefix, second) => Some(vmux_command::Shortcut::Chord(
                prefix.to_key_combo()?,
                second.to_key_combo()?,
            )),
            ShortcutDef::Leader(second) => Some(vmux_command::Shortcut::Chord(
                *leader,
                second.to_key_combo()?,
            )),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct KeyComboDef {
    pub key: String,
    #[serde(default)]
    pub ctrl: bool,
    #[serde(default)]
    pub shift: bool,
    #[serde(default)]
    pub alt: bool,
    #[serde(default)]
    pub super_key: bool,
}

impl KeyComboDef {
    pub fn to_key_combo(&self) -> Option<vmux_command::KeyCombo> {
        let resolved = vmux_command::ResolvedKey::parse(&self.key)?;
        Some(vmux_command::KeyCombo {
            key: resolved.key,
            modifiers: vmux_command::Modifiers {
                ctrl: self.ctrl,
                shift: self.shift || resolved.implicit_shift,
                alt: self.alt,
                super_key: self.super_key,
            },
        })
    }
}
