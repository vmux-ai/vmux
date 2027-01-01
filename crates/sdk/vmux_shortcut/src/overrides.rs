use std::path::PathBuf;
use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use vmux_ecs::UiIpcSet;
use vmux_manifest::command::{NormalizedWhen, When};
use vmux_profile::{ActiveProfile, ProfileDirectories, StateDirectory};
use vmux_store::{
    DocumentFormat, DocumentLoaded, DocumentPlugin, DocumentRecovered, DocumentStoreConfig,
    DocumentStoreSet, DocumentWriteMode,
};

use crate::ShortcutSyncSet;
use crate::Stroke;
use crate::settings::{BindingDef, KeyComboDef, ResolvedKeyCombo};

const MAX_OVERRIDES_BYTES: u64 = 1024 * 1024;
const SHORTCUT_OVERRIDES_SCHEMA_VERSION: u32 = 1;

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RebindRequest {
    pub target: Option<Entity>,
    pub command_id: String,
    pub strokes: Vec<Stroke>,
    pub scope: Option<String>,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ClearRequest {
    pub command_id: String,
    pub scope: Option<String>,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ResetRequest {
    pub command_id: String,
    pub scope: Option<String>,
}

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ResetAllRequest;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OverrideEntry {
    Bound(BindingDef),
    Cleared,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OverrideRecord {
    pub command_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    pub entry: OverrideEntry,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OverridesDocument {
    pub version: u32,
    #[serde(default)]
    pub overrides: Vec<OverrideRecord>,
}

impl Default for OverridesDocument {
    fn default() -> Self {
        Self {
            version: SHORTCUT_OVERRIDES_SCHEMA_VERSION,
            overrides: Vec::new(),
        }
    }
}

impl From<&Stroke> for KeyComboDef {
    fn from(stroke: &Stroke) -> Self {
        Self {
            key: stroke.code.clone(),
            ctrl: stroke.ctrl,
            shift: stroke.shift,
            alt: stroke.alt,
            super_key: stroke.super_key,
        }
    }
}

impl TryFrom<&[Stroke]> for BindingDef {
    type Error = ();

    fn try_from(strokes: &[Stroke]) -> Result<Self, Self::Error> {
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

pub(crate) struct OverridesPlugin {
    pub(crate) persist: bool,
}

impl Plugin for OverridesPlugin {
    fn build(&self, app: &mut App) {
        if self.persist {
            app.add_plugins(DocumentPlugin::<OverridesDocument>::new(
                DocumentStoreConfig {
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
                },
            ))
            .add_systems(Update, sync_store_path.before(DocumentStoreSet::Sync))
            .add_systems(
                Update,
                observe_store_events.after(DocumentStoreSet::Collect),
            );
        } else {
            let world = app.world_mut();
            if world
                .query::<&OverridesDocument>()
                .iter(world)
                .next()
                .is_none()
            {
                world.spawn((
                    Name::new("Shortcut overrides"),
                    OverridesDocument::default(),
                ));
            }
        }
        app.add_message::<RebindRequest>()
            .add_message::<ClearRequest>()
            .add_message::<ResetRequest>()
            .add_message::<ResetAllRequest>()
            .add_systems(
                Update,
                (apply_rebind, apply_clear, apply_reset, apply_reset_all)
                    .chain()
                    .after(UiIpcSet::Dispatch)
                    .before(ShortcutSyncSet),
            );
    }
}

fn sync_store_path(
    If(dirs): If<Single<&ProfileDirectories, With<ActiveProfile>>>,
    If(mut config): If<Single<&mut DocumentStoreConfig<OverridesDocument>>>,
) {
    let target = Some(PathBuf::from(StateDirectory(&dirs.0)).join("shortcuts.ron"));
    if config.path != target {
        config.path = target;
    }
}

fn observe_store_events(
    mut loaded: MessageReader<DocumentLoaded<OverridesDocument>>,
    mut recovered: MessageReader<DocumentRecovered<OverridesDocument>>,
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

fn apply_rebind(
    mut requests: PopulatedMessageReader<RebindRequest>,
    If(mut doc): If<Single<&mut OverridesDocument>>,
) {
    for payload in requests.read() {
        let command_id = payload.command_id.trim();
        if command_id.is_empty() {
            continue;
        }
        let Ok(def) = BindingDef::try_from(payload.strokes.as_slice()) else {
            continue;
        };
        let scope = payload
            .scope
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .and_then(|s| When::try_from(s).ok())
            .map(|when| NormalizedWhen::from(&when).0);
        let next = OverrideRecord {
            command_id: command_id.to_string(),
            scope,
            entry: OverrideEntry::Bound(def),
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
}

fn apply_clear(
    mut requests: PopulatedMessageReader<ClearRequest>,
    If(mut doc): If<Single<&mut OverridesDocument>>,
) {
    for payload in requests.read() {
        let command_id = payload.command_id.trim();
        if command_id.is_empty() {
            continue;
        }
        let scope = payload
            .scope
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .and_then(|s| When::try_from(s).ok())
            .map(|when| NormalizedWhen::from(&when).0);
        let next = OverrideRecord {
            command_id: command_id.to_string(),
            scope,
            entry: OverrideEntry::Cleared,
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
}

fn apply_reset(
    mut requests: PopulatedMessageReader<ResetRequest>,
    If(mut doc): If<Single<&mut OverridesDocument>>,
) {
    for payload in requests.read() {
        let command_id = payload.command_id.trim();
        if command_id.is_empty() {
            continue;
        }
        let scope = payload
            .scope
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .and_then(|s| When::try_from(s).ok())
            .map(|when| NormalizedWhen::from(&when).0);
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
}

fn apply_reset_all(
    mut requests: PopulatedMessageReader<ResetAllRequest>,
    If(mut doc): If<Single<&mut OverridesDocument>>,
) {
    let mut triggered = false;
    for _ in requests.read() {
        triggered = true;
    }
    if triggered && !doc.overrides.is_empty() {
        doc.overrides.clear();
        doc.version = SHORTCUT_OVERRIDES_SCHEMA_VERSION;
    }
}
