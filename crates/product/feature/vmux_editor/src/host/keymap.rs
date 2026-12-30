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
    kind: KeymapKind,
    maps: Vec<KeyMapping>,
    leader: String,
}

impl KeymapConfig {
    pub(super) fn resolve(settings: Option<&crate::EditorSettings>) -> Self {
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

    pub(super) fn keymap(&self) -> EditorKeymap {
        EditorKeymap(self.kind)
    }

    pub(super) fn parser(&self) -> vim::VimKeymap {
        let mut parser = vim::VimKeymap::from((self.maps.as_slice(), self.leader.as_str()));
        parser.applied_config = Some(self.clone());
        parser
    }

    pub(super) fn initial_mode(&self) -> EditMode {
        match self.kind {
            KeymapKind::Vscode => EditMode::Insert,
            KeymapKind::Vim => EditMode::Normal,
        }
    }

    pub(super) fn kind(&self) -> KeymapKind {
        self.kind
    }
}
