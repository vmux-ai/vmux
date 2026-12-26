use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use vmux_ecs::profile::{ActiveProfile, ProfileDirectories};
use vmux_ecs::store::{
    DocumentFormat, DocumentLoaded, DocumentPlugin, DocumentRecovered, DocumentStoreConfig,
    DocumentStoreSet, DocumentWriteMode,
};
use vmux_ecs::{UiEvent, UiIpcEventPlugin};
use vmux_feature::command::When;

use crate::settings::{KeyComboDef, ResolvedKeyCombo, ShortcutDef};
use crate::{
    ClearShortcutRequest, RebindShortcutRequest, ResetAllShortcutsRequest, ResetShortcutRequest,
    ShortcutStroke,
};

const MAX_OVERRIDES_BYTES: u64 = 1024 * 1024;
const SHORTCUT_OVERRIDES_SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShortcutOverrideEntry {
    Bound(ShortcutDef),
    Cleared,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShortcutOverrideRecord {
    pub command_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    pub entry: ShortcutOverrideEntry,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShortcutOverridesDocument {
    pub version: u32,
    #[serde(default)]
    pub overrides: Vec<ShortcutOverrideRecord>,
}

impl Default for ShortcutOverridesDocument {
    fn default() -> Self {
        Self {
            version: SHORTCUT_OVERRIDES_SCHEMA_VERSION,
            overrides: Vec::new(),
        }
    }
}

impl From<&ShortcutStroke> for KeyComboDef {
    fn from(stroke: &ShortcutStroke) -> Self {
        Self {
            key: stroke.code.clone(),
            ctrl: stroke.ctrl,
            shift: stroke.shift,
            alt: stroke.alt,
            super_key: stroke.super_key,
        }
    }
}

impl TryFrom<&[ShortcutStroke]> for ShortcutDef {
    type Error = ();

    fn try_from(strokes: &[ShortcutStroke]) -> Result<Self, Self::Error> {
        match strokes {
            [single] => {
                let def = KeyComboDef::from(single);
                ResolvedKeyCombo::try_from(&def).map_err(|_| ())?;
                Ok(Self::Direct(def))
            }
            [prefix, second] => {
                let first_def = KeyComboDef::from(prefix);
                let second_def = KeyComboDef::from(second);
                ResolvedKeyCombo::try_from(&first_def).map_err(|_| ())?;
                ResolvedKeyCombo::try_from(&second_def).map_err(|_| ())?;
                Ok(Self::Chord(first_def, second_def))
            }
            _ => Err(()),
        }
    }
}

pub(crate) struct ShortcutOverridesPlugin;

impl Plugin for ShortcutOverridesPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            DocumentPlugin::<ShortcutOverridesDocument>::new(DocumentStoreConfig {
                format: DocumentFormat::Ron,
                pretty: true,
                trailing_newline: true,
                schema_version: Some(SHORTCUT_OVERRIDES_SCHEMA_VERSION),
                debounce: Duration::from_millis(250),
                periodic: None,
                max_bytes: MAX_OVERRIDES_BYTES,
                write_mode: DocumentWriteMode::Mode(0o644),
                recover_corrupt: true,
                ..Default::default()
            }),
            UiIpcEventPlugin::<(
                RebindShortcutRequest,
                ClearShortcutRequest,
                ResetShortcutRequest,
                ResetAllShortcutsRequest,
            )>::default(),
        ))
        .add_observer(on_rebind)
        .add_observer(on_clear)
        .add_observer(on_reset)
        .add_observer(on_reset_all)
        .add_systems(Update, sync_store_path.before(DocumentStoreSet::Sync))
        .add_systems(
            Update,
            observe_store_events.after(DocumentStoreSet::Collect),
        );
    }
}

fn sync_store_path(
    profiles: Query<&ProfileDirectories, With<ActiveProfile>>,
    mut configs: Query<&mut DocumentStoreConfig<ShortcutOverridesDocument>>,
) {
    let (Ok(dirs), Ok(mut config)) = (profiles.single(), configs.single_mut()) else {
        return;
    };
    let target = Some(dirs.0.profile().join("shortcuts.ron"));
    if config.path != target {
        config.path = target;
    }
}

fn observe_store_events(
    mut loaded: MessageReader<DocumentLoaded<ShortcutOverridesDocument>>,
    mut recovered: MessageReader<DocumentRecovered<ShortcutOverridesDocument>>,
) {
    for event in loaded.read() {
        if let Err(error) = &event.result {
            tracing::warn!(
                "failed to load shortcut overrides from {}: {error}",
                event.path.display()
            );
        }
    }
    for event in recovered.read() {
        tracing::warn!(
            "recovered corrupt shortcut overrides {} -> {}: {}",
            event.path.display(),
            event.backup_path.display(),
            event.error
        );
    }
}

fn on_rebind(
    trigger: On<UiEvent<RebindShortcutRequest>>,
    mut docs: Query<&mut ShortcutOverridesDocument>,
) {
    let Ok(mut doc) = docs.single_mut() else {
        return;
    };
    let payload = &trigger.event().payload;
    let command_id = payload.command_id.trim();
    if command_id.is_empty() {
        return;
    }
    let Ok(def) = ShortcutDef::try_from(payload.strokes.as_slice()) else {
        return;
    };
    let scope = payload
        .scope
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .and_then(When::parse)
        .map(|when| when.normalized());
    let next = ShortcutOverrideRecord {
        command_id: command_id.to_string(),
        scope,
        entry: ShortcutOverrideEntry::Bound(def),
    };
    doc.version = SHORTCUT_OVERRIDES_SCHEMA_VERSION;
    if let Some(existing) = doc
        .overrides
        .iter_mut()
        .find(|record| record.command_id == next.command_id && record.scope == next.scope)
    {
        *existing = next;
    } else {
        doc.overrides.push(next);
    }
}

fn on_clear(
    trigger: On<UiEvent<ClearShortcutRequest>>,
    mut docs: Query<&mut ShortcutOverridesDocument>,
) {
    let Ok(mut doc) = docs.single_mut() else {
        return;
    };
    let payload = &trigger.event().payload;
    let command_id = payload.command_id.trim();
    if command_id.is_empty() {
        return;
    }
    let scope = payload
        .scope
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .and_then(When::parse)
        .map(|when| when.normalized());
    let next = ShortcutOverrideRecord {
        command_id: command_id.to_string(),
        scope,
        entry: ShortcutOverrideEntry::Cleared,
    };
    doc.version = SHORTCUT_OVERRIDES_SCHEMA_VERSION;
    if let Some(existing) = doc
        .overrides
        .iter_mut()
        .find(|record| record.command_id == next.command_id && record.scope == next.scope)
    {
        *existing = next;
    } else {
        doc.overrides.push(next);
    }
}

fn on_reset(
    trigger: On<UiEvent<ResetShortcutRequest>>,
    mut docs: Query<&mut ShortcutOverridesDocument>,
) {
    let Ok(mut doc) = docs.single_mut() else {
        return;
    };
    let payload = &trigger.event().payload;
    let command_id = payload.command_id.trim();
    if command_id.is_empty() {
        return;
    }
    let scope = payload
        .scope
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .and_then(When::parse)
        .map(|when| when.normalized());
    let before = doc.overrides.len();
    doc.overrides.retain(|record| {
        if record.command_id != command_id {
            return true;
        }
        match &scope {
            Some(target) => record.scope.as_ref() != Some(target),
            None => false,
        }
    });
    if doc.overrides.len() != before {
        doc.version = SHORTCUT_OVERRIDES_SCHEMA_VERSION;
    }
}

fn on_reset_all(
    _trigger: On<UiEvent<ResetAllShortcutsRequest>>,
    mut docs: Query<&mut ShortcutOverridesDocument>,
) {
    let Ok(mut doc) = docs.single_mut() else {
        return;
    };
    if !doc.overrides.is_empty() {
        doc.overrides.clear();
        doc.version = SHORTCUT_OVERRIDES_SCHEMA_VERSION;
    }
}
