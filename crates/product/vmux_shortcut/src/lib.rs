#[cfg(feature = "host")]
use bevy_ecs::prelude::{Component, Entity, EntityEvent};
#[cfg(feature = "host")]
pub use claim::KeyContextUpdate;
#[cfg(feature = "host")]
pub use host::{
    CaptureFocus, CatalogView, CloseViewRequest, CollectionViewRequest, ProbeClearRequest,
    ProbePressRequest, RebindTargetRequest, ShortcutCaptureSet, ShortcutPlugin, ShortcutProjectSet,
};
#[cfg(feature = "host")]
pub use input::{
    BypassKeymap, CommandCaller, GLOBAL_HOTKEY_SCOPE, GlobalHotkeyBinding, GlobalHotkeyBindings,
    PendingPrefix, ShortcutSyncSet,
};
#[cfg(feature = "host")]
pub use overrides::{
    ClearRequest, OverrideEntry, OverrideRecord, OverridesDocument, RebindRequest, ResetAllRequest,
    ResetRequest,
};
use rkyv::{Archive, Deserialize as RkyvDeserialize, Serialize as RkyvSerialize};
use serde::{Deserialize, Serialize};
#[cfg(feature = "host")]
pub use settings::{BindingConfig, BindingDef, KeyComboDef, Settings};
use vmux_ecs::CollectionView;

#[cfg(feature = "host")]
#[vmux_manifest::manifest("vmux.ron")]
pub(crate) struct Feature;

#[cfg(feature = "host")]
#[derive(EntityEvent, Clone, Debug)]
pub struct ProbePress {
    #[event_target]
    pub target: Entity,
    pub stroke: Stroke,
    pub pressed_at_ms: i64,
}

#[cfg(feature = "host")]
impl From<(Entity, Stroke, i64)> for ProbePress {
    fn from((target, stroke, pressed_at_ms): (Entity, Stroke, i64)) -> Self {
        Self {
            target,
            stroke,
            pressed_at_ms,
        }
    }
}

#[derive(
    Clone,
    Debug,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    Archive,
    RkyvSerialize,
    RkyvDeserialize,
)]
pub struct RebindTarget {
    pub command_id: String,
    #[serde(default)]
    pub scope: Option<String>,
}

#[derive(
    Clone,
    Debug,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    Archive,
    RkyvSerialize,
    RkyvDeserialize,
)]
pub enum ProbeStatus {
    #[default]
    Idle,
    Pending,
    Match(Vec<String>),
    Contextual(Vec<String>),
    Miss,
}

#[derive(
    Clone,
    Debug,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    Archive,
    RkyvSerialize,
    RkyvDeserialize,
)]
pub struct Conflict {
    pub command_id: String,
    pub chord: String,
    #[serde(default)]
    pub scope: Option<String>,
}

#[derive(
    Clone,
    Debug,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    Archive,
    RkyvSerialize,
    RkyvDeserialize,
)]
#[cfg_attr(feature = "host", derive(Component))]
pub struct CatalogSnapshot {
    pub groups: Vec<Group>,
    pub probe_sequence: Vec<Stroke>,
    pub probe_status: ProbeStatus,
    pub shortcut_count: u32,
    pub collection_view: CollectionView,
    #[serde(default)]
    pub conflicts: Vec<Conflict>,
    #[serde(default)]
    pub customized_count: u32,
    #[serde(default)]
    pub recording_target: Option<RebindTarget>,
}

#[derive(
    Clone,
    Debug,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    Archive,
    RkyvSerialize,
    RkyvDeserialize,
)]
pub struct Group {
    pub name: String,
    pub entries: Vec<Entry>,
}

#[derive(
    Clone,
    Debug,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    Archive,
    RkyvSerialize,
    RkyvDeserialize,
)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub shortcuts: Vec<BindingView>,
    #[serde(default)]
    pub is_customized: bool,
    #[serde(default)]
    pub default_chord: Option<String>,
    #[serde(default)]
    pub conflicts: Vec<Conflict>,
}

#[derive(
    Clone,
    Debug,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    Archive,
    RkyvSerialize,
    RkyvDeserialize,
)]
pub struct BindingView {
    pub label: String,
    pub strokes: Vec<Stroke>,
    pub resolves: bool,
    pub contexts: Vec<String>,
    #[serde(default)]
    pub emphasized: bool,
}

#[derive(
    Clone,
    Debug,
    Default,
    PartialEq,
    Eq,
    Hash,
    Serialize,
    Deserialize,
    Archive,
    RkyvSerialize,
    RkyvDeserialize,
)]
pub struct Stroke {
    pub code: String,
    pub label: String,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub super_key: bool,
}

#[cfg(feature = "host")]
mod claim;
#[cfg(feature = "host")]
mod host;
#[cfg(feature = "host")]
mod input;
#[cfg(feature = "host")]
mod overrides;
#[cfg(feature = "host")]
pub mod settings;

#[cfg(feature = "ui")]
pub mod ui;

#[cfg(test)]
mod tests {
    use super::*;
    use rkyv::rancor;

    #[test]
    fn catalog_snapshot_round_trips_projected_shortcuts() {
        let state = CatalogSnapshot {
            probe_sequence: vec![Stroke {
                code: "KeyK".to_string(),
                label: "K".to_string(),
                ctrl: true,
                ..Default::default()
            }],
            probe_status: ProbeStatus::Pending,
            shortcut_count: 3,
            customized_count: 1,
            conflicts: vec![Conflict {
                command_id: "close_pane".to_string(),
                chord: "⌃K".to_string(),
                scope: None,
            }],
            ..Default::default()
        };

        let bytes = rkyv::to_bytes::<rancor::Error>(&state).unwrap();
        let decoded = rkyv::from_bytes::<CatalogSnapshot, rancor::Error>(&bytes).unwrap();

        assert_eq!(decoded.shortcut_count, 3);
        assert_eq!(decoded.customized_count, 1);
        assert_eq!(decoded.conflicts.len(), 1);
        assert_eq!(decoded.probe_sequence[0].code, "KeyK");
        assert_eq!(decoded.probe_status, ProbeStatus::Pending);
    }
}
