use vmux_api::json::JsonValue;

#[vmux_api::ui_event]
pub struct CheckForUpdatesEvent;

#[vmux_api::contract(Default, Eq)]
pub enum UpdateCheckStatus {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Downloading {
        version: String,
    },
    Installing {
        version: String,
    },
    Ready {
        version: String,
    },
    Failed,
    Unavailable,
}

#[derive(bevy_ecs::prelude::Message, Clone, Copy, Debug, Default)]
pub struct CheckForUpdatesRequest;

#[derive(bevy_ecs::prelude::Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct CurrentUpdateCheckStatus(pub UpdateCheckStatus);

#[vmux_api::ui_event(Default, Eq, version = 2)]
pub struct SettingsRequest {
    pub path: String,
    pub value: JsonValue,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct SettingsEditRequest {
    pub path: String,
    pub draft: String,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct SettingsFilterRequest {
    pub query: String,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct SettingsResetRequest {
    pub path: String,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct SettingsFlagsFilterUiEvent {
    pub query: String,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct SetFlagOverrideUiEvent {
    pub key: String,
    pub value: crate::state::FlagRowValue,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct ClearFlagOverrideUiEvent {
    pub key: String,
}

#[cfg(test)]
mod tests {
    use rkyv::rancor;

    use super::*;

    #[test]
    fn settings_request_rkyv_roundtrip() {
        let original = SettingsRequest {
            path: "layout.pane.gap".to_string(),
            value: serde_json::json!(12.0).into(),
        };
        let bytes = rkyv::to_bytes::<rancor::Error>(&original).expect("ser");
        let decoded = rkyv::from_bytes::<SettingsRequest, rancor::Error>(&bytes).expect("de");
        assert_eq!(decoded, original);
    }

    #[test]
    fn check_for_updates_event_rkyv_roundtrip() {
        let original = CheckForUpdatesEvent;
        let bytes = rkyv::to_bytes::<rancor::Error>(&original).expect("ser");
        let decoded = rkyv::from_bytes::<CheckForUpdatesEvent, rancor::Error>(&bytes).expect("de");
        assert_eq!(decoded, original);
    }
}
