#[cfg(feature = "host")]
pub use host::{ShortcutCaptureSet, ShortcutPlugin};
#[cfg(feature = "host")]
pub use input::{
    GLOBAL_HOTKEY_SCOPE, GlobalHotkeyBinding, GlobalHotkeyBindings, PendingPrefix,
    ShortcutInputPlugin, ShortcutSyncSet,
};
#[cfg(feature = "host")]
pub use overrides::{ShortcutOverrideEntry, ShortcutOverrideRecord, ShortcutOverridesDocument};
#[cfg(feature = "host")]
pub use settings::{KeyComboDef, ShortcutBindingConfig, ShortcutDef, ShortcutSettings};

#[cfg(feature = "host")]
#[vmux_feature::manifest("vmux.ron")]
pub(crate) struct Feature;

#[cfg(feature = "host")]
#[derive(bevy_ecs::prelude::EntityEvent, Clone, Debug)]
pub struct ShortcutProbePress {
    #[event_target]
    pub target: bevy_ecs::prelude::Entity,
    pub stroke: ShortcutStroke,
    pub pressed_at_ms: i64,
}

#[cfg(feature = "host")]
impl From<(bevy_ecs::prelude::Entity, ShortcutStroke, i64)> for ShortcutProbePress {
    fn from(
        (target, stroke, pressed_at_ms): (bevy_ecs::prelude::Entity, ShortcutStroke, i64),
    ) -> Self {
        Self {
            target,
            stroke,
            pressed_at_ms,
        }
    }
}

#[vmux_api::ui_event(Eq)]
pub struct ShortcutProbePressRequest {
    pub stroke: ShortcutStroke,
}

#[vmux_api::ui_event]
pub struct ShortcutProbeClearRequest;

#[vmux_api::ui_event(Copy, Eq)]
pub struct ShortcutCollectionViewRequest {
    pub view: vmux_ecs::CollectionView,
}

#[vmux_api::ui_event(Eq)]
pub struct RebindShortcutRequest {
    pub command_id: String,
    pub strokes: Vec<ShortcutStroke>,
    #[serde(default)]
    pub scope: Option<String>,
}

#[vmux_api::ui_event(Eq)]
pub struct ClearShortcutRequest {
    pub command_id: String,
    #[serde(default)]
    pub scope: Option<String>,
}

#[vmux_api::ui_event(Eq)]
pub struct ResetShortcutRequest {
    pub command_id: String,
    #[serde(default)]
    pub scope: Option<String>,
}

#[vmux_api::ui_event]
pub struct ResetAllShortcutsRequest;

#[vmux_api::contract(Default, Eq)]
pub struct ShortcutRebindTarget {
    pub command_id: String,
    #[serde(default)]
    pub scope: Option<String>,
}

#[vmux_api::ui_event(Eq)]
pub struct ShortcutRebindTargetRequest {
    pub target: Option<ShortcutRebindTarget>,
}

#[vmux_api::contract(Default, Eq)]
pub enum ShortcutProbeStatus {
    #[default]
    Idle,
    Pending,
    Match(Vec<String>),
    Contextual(Vec<String>),
    Miss,
}

#[vmux_api::contract(Default, Eq)]
pub struct ShortcutConflict {
    pub command_id: String,
    pub chord: String,
    #[serde(default)]
    pub scope: Option<String>,
}

#[vmux_api::ui_state(Default)]
pub struct ShortcutUiState {
    pub groups: Vec<ShortcutGroup>,
    pub probe_sequence: Vec<ShortcutStroke>,
    pub probe_status: ShortcutProbeStatus,
    pub shortcut_count: u32,
    pub collection_view: vmux_ecs::CollectionView,
    #[serde(default)]
    pub conflicts: Vec<ShortcutConflict>,
    #[serde(default)]
    pub customized_count: u32,
    #[serde(default)]
    pub recording_target: Option<ShortcutRebindTarget>,
}

#[vmux_api::contract(Default, Eq)]
pub struct ShortcutGroup {
    pub name: String,
    pub entries: Vec<ShortcutEntry>,
}

#[vmux_api::contract(Default, Eq)]
pub struct ShortcutEntry {
    pub id: String,
    pub name: String,
    pub shortcuts: Vec<ShortcutBinding>,
    #[serde(default)]
    pub is_customized: bool,
    #[serde(default)]
    pub default_chord: Option<String>,
    #[serde(default)]
    pub conflicts: Vec<ShortcutConflict>,
}

#[vmux_api::contract(Default, Eq)]
pub struct ShortcutBinding {
    pub label: String,
    pub strokes: Vec<ShortcutStroke>,
    pub resolves: bool,
    pub contexts: Vec<String>,
    #[serde(default)]
    pub emphasized: bool,
}

#[vmux_api::contract(Default, Eq, Hash)]
pub struct ShortcutStroke {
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

    #[test]
    fn ui_state_round_trips_projected_shortcuts() {
        let state = ShortcutUiState {
            probe_sequence: vec![ShortcutStroke {
                code: "KeyK".to_string(),
                label: "K".to_string(),
                ctrl: true,
                ..Default::default()
            }],
            probe_status: ShortcutProbeStatus::Pending,
            shortcut_count: 3,
            customized_count: 1,
            conflicts: vec![ShortcutConflict {
                command_id: "close_pane".to_string(),
                chord: "⌃K".to_string(),
                scope: None,
            }],
            ..Default::default()
        };

        let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&state).unwrap();
        let decoded = rkyv::from_bytes::<ShortcutUiState, rkyv::rancor::Error>(&bytes).unwrap();

        assert_eq!(decoded.shortcut_count, 3);
        assert_eq!(decoded.customized_count, 1);
        assert_eq!(decoded.conflicts.len(), 1);
        assert_eq!(decoded.probe_sequence[0].code, "KeyK");
        assert_eq!(decoded.probe_status, ShortcutProbeStatus::Pending);
    }
}
