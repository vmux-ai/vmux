use bevy_ecs::prelude::Component;

use crate::edit::command::{EditCommand, EditMode};
use vmux_api::editor::KeyMapping;
pub use vmux_api::editor::KeymapKind;

pub mod mapping;
pub mod vim;
pub mod vscode;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Mods {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub meta: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct KeyInput {
    pub key: String,
    pub mods: Mods,
    pub repeat: bool,
}

impl From<&KeyInput> for Option<EditCommand> {
    fn from(input: &KeyInput) -> Self {
        match input.key.as_str() {
            "F12" if input.mods.shift => Some(EditCommand::FindReferences),
            "F12" => Some(EditCommand::GotoDefinition),
            "F2" => Some(EditCommand::BeginRename),
            _ => None,
        }
    }
}

#[derive(Component)]
pub struct EditorKeymap(pub KeymapKind);

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct KeymapConfig {
    pub(super) kind: KeymapKind,
    maps: Vec<KeyMapping>,
    leader: String,
}

impl From<Option<&crate::EditorSettings>> for KeymapConfig {
    fn from(settings: Option<&crate::EditorSettings>) -> Self {
        let Some(settings) = settings else {
            return Self {
                kind: KeymapKind::default(),
                maps: Vec::new(),
                leader: " ".to_string(),
            };
        };
        Self {
            kind: settings.keymap,
            maps: settings.mappings.clone(),
            leader: settings.leader.clone(),
        }
    }
}

impl From<&KeymapConfig> for vim::VimKeymap {
    fn from(config: &KeymapConfig) -> Self {
        let mut parser = Self::from((config.maps.as_slice(), config.leader.as_str()));
        parser.applied_config = Some(config.clone());
        parser
    }
}

impl From<&KeymapConfig> for EditMode {
    fn from(config: &KeymapConfig) -> Self {
        match config.kind {
            KeymapKind::Vscode => Self::Insert,
            KeymapKind::Vim => Self::Normal,
        }
    }
}
