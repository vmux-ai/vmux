use serde_json::{Map, Value};

use crate::protocol::ExtensionApiError;

use super::super::model::ExtensionWindowSnapshot;
use super::{VirtualWindows, WindowUpdatePatch};

impl VirtualWindows<'_, '_> {
    pub(super) fn build_created_snapshot(
        fields: &Map<String, Value>,
        base: Option<&ExtensionWindowSnapshot>,
        id: i32,
        focused: bool,
        window_type: &str,
        state: &str,
    ) -> ExtensionWindowSnapshot {
        let integer = |key: &str| {
            fields
                .get(key)
                .and_then(Value::as_i64)
                .and_then(|value| i32::try_from(value).ok())
        };
        let positive = |key: &str| {
            fields
                .get(key)
                .and_then(Value::as_u64)
                .and_then(|value| u32::try_from(value).ok())
                .filter(|value| *value > 0 && *value <= super::MAX_WINDOW_DIMENSION)
                .map(|value| value as i32)
        };
        ExtensionWindowSnapshot {
            id,
            focused,
            left: integer("left")
                .or_else(|| base.map(|window| window.left))
                .unwrap_or(0),
            top: integer("top")
                .or_else(|| base.map(|window| window.top))
                .unwrap_or(0),
            width: positive("width")
                .or_else(|| base.map(|window| window.width))
                .unwrap_or(800),
            height: positive("height")
                .or_else(|| base.map(|window| window.height))
                .unwrap_or(600),
            incognito: false,
            window_type: window_type.into(),
            state: state.into(),
            always_on_top: false,
        }
    }

    pub(super) fn validate_create_fields(
        fields: &Map<String, Value>,
    ) -> Result<(), ExtensionApiError> {
        if fields.get("incognito").and_then(Value::as_bool) == Some(true) {
            return Err(ExtensionApiError::new(
                "unsupported_option",
                "incognito extension windows are unavailable",
            ));
        }
        let state = fields
            .get("state")
            .and_then(Value::as_str)
            .unwrap_or("normal");
        WindowUpdatePatch::validate_state(state)?;
        if state != "normal"
            && ["left", "top", "width", "height"]
                .iter()
                .any(|key| fields.contains_key(*key))
        {
            return Err(ExtensionApiError::new(
                "invalid_arguments",
                "window bounds cannot be combined with this state",
            ));
        }
        let window_type = fields
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("normal");
        if !matches!(window_type, "normal" | "popup" | "panel") {
            return Err(ExtensionApiError::new(
                "invalid_arguments",
                "extension window type is invalid",
            ));
        }
        if fields.contains_key("tabId") {
            return Err(ExtensionApiError::new(
                "unsupported_option",
                "moving an existing tab into an extension window is unavailable",
            ));
        }
        Ok(())
    }
}
