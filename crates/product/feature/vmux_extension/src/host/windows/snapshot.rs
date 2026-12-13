use bevy_ecs::prelude::*;
use serde_json::Value;

use crate::protocol::ApiRequest;

use super::super::bridge::BridgeAuthorization;
use super::super::model::{ExtensionModelEvent, ExtensionTabSnapshot, ExtensionWindowSnapshot};
use super::WINDOW_ID_NONE;

#[derive(Component, Clone, Debug)]
pub(super) struct VirtualWindowSnapshot {
    pub(super) focused: bool,
    pub(super) left: i32,
    pub(super) top: i32,
    pub(super) width: i32,
    pub(super) height: i32,
    pub(super) window_type: String,
    pub(super) state: String,
}

impl VirtualWindowSnapshot {
    pub(super) fn from_snapshot(window: &ExtensionWindowSnapshot) -> Self {
        Self {
            focused: window.focused,
            left: window.left,
            top: window.top,
            width: window.width,
            height: window.height,
            window_type: window.window_type.clone(),
            state: window.state.clone(),
        }
    }
}

pub(super) struct VirtualWindowView<'a>(pub(super) &'a VirtualWindowSnapshot);

impl VirtualWindowView<'_> {
    pub(super) fn to_snapshot(&self, id: i32) -> ExtensionWindowSnapshot {
        ExtensionWindowSnapshot {
            id,
            focused: self.0.focused,
            left: self.0.left,
            top: self.0.top,
            width: self.0.width,
            height: self.0.height,
            incognito: false,
            window_type: self.0.window_type.clone(),
            state: self.0.state.clone(),
            always_on_top: false,
        }
    }

    pub(super) fn fallback(id: i32) -> ExtensionWindowSnapshot {
        ExtensionWindowSnapshot {
            id,
            focused: true,
            left: 0,
            top: 0,
            width: 1920,
            height: 1080,
            incognito: false,
            window_type: "normal".into(),
            state: "normal".into(),
            always_on_top: false,
        }
    }

    pub(super) fn disclosed_value(
        window: &ExtensionWindowSnapshot,
        tabs: Vec<ExtensionTabSnapshot>,
        populate: bool,
        request: &ApiRequest,
        authorization: &BridgeAuthorization,
    ) -> Value {
        let mut value = serde_json::to_value(window).expect("extension window serializes");
        if populate {
            let mut entries = Vec::with_capacity(tabs.len());
            for (index, tab) in tabs.into_iter().enumerate() {
                entries.push(tab.disclosed_value(window.id, index as u32, request, authorization));
            }
            value
                .as_object_mut()
                .expect("window object")
                .insert("tabs".into(), Value::Array(entries));
        }
        value
    }

    pub(super) fn matches_type(window: &ExtensionWindowSnapshot, options: Option<&Value>) -> bool {
        let Some(types) = options
            .and_then(|options| options.get("windowTypes"))
            .and_then(Value::as_array)
        else {
            return true;
        };
        types
            .iter()
            .filter_map(Value::as_str)
            .any(|window_type| window_type == window.window_type)
    }

    pub(super) fn events_since(
        before: &ExtensionWindowSnapshot,
        after: &ExtensionWindowSnapshot,
    ) -> Vec<ExtensionModelEvent> {
        let mut events = Vec::new();
        if before.left != after.left
            || before.top != after.top
            || before.width != after.width
            || before.height != after.height
        {
            events.push(ExtensionModelEvent::WindowBoundsChanged(after.clone()));
        }
        if before.focused != after.focused {
            events.push(ExtensionModelEvent::WindowFocusChanged {
                window_id: if after.focused {
                    after.id
                } else {
                    WINDOW_ID_NONE
                },
            });
        }
        events
    }
}
