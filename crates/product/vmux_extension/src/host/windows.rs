use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use serde::Deserialize;

use crate::protocol::ExtensionApiError;

use super::model::{
    ExtensionModelEvent as ModelEvent, ExtensionWindowSnapshot, VirtualWindowModelEvent,
};
pub(super) use snapshot::VirtualWindowSnapshot;
pub use urls::CloseExtensionWindowRequest;
pub(super) use urls::{MatchingPageUrl, SameDocumentUrl, VirtualWindowTabs, VirtualWindowUrls};

mod create;
mod create_spec;
mod lifecycle;
mod list;
mod read;
mod remove;
mod snapshot;
#[cfg(test)]
mod tests;
mod update;
mod urls;

pub(crate) struct ExtensionWindowsPlugin;

impl Plugin for ExtensionWindowsPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<OpenExtensionWindowRequest>()
            .add_message::<CloseExtensionWindowRequest>()
            .add_message::<UpdateHostWindowRequest>()
            .add_message::<VirtualWindowModelEvent>()
            .add_observer(emit_model_event)
            .add_plugins((
                lifecycle::LifecyclePlugin,
                read::ReadPlugin,
                list::ListPlugin,
                create::CreatePlugin,
                update::UpdatePlugin,
                remove::RemovePlugin,
            ));
    }
}

#[derive(Event)]
pub(crate) struct EmitWindowModelEvent {
    pub(crate) owner: Option<String>,
    pub(crate) event: ModelEvent,
}

fn emit_model_event(
    trigger: On<EmitWindowModelEvent>,
    mut events: MessageWriter<ModelEvent>,
    mut virtual_events: MessageWriter<VirtualWindowModelEvent>,
) {
    let payload = trigger.event();
    if let Some(owner) = payload.owner.as_deref() {
        virtual_events.write(VirtualWindowModelEvent {
            owner: owner.to_string(),
            event: payload.event.clone(),
        });
    } else {
        events.write(payload.event.clone());
    }
}

#[derive(SystemSet, Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(super) struct WindowRequestSet;

pub const WINDOW_ID_NONE: i32 = -1;
pub const WINDOW_ID_CURRENT: i32 = -2;
pub(super) const FIRST_VIRTUAL_WINDOW_ID: i32 = 1_000_000_000;
pub(super) const FALLBACK_HOST_WINDOW_ID: i32 = 1;
pub(super) const MAX_WINDOW_DIMENSION: u32 = 16_384;

#[derive(Component)]
pub(super) struct ExtensionWindowSequence(pub(super) i32);

impl Default for ExtensionWindowSequence {
    fn default() -> Self {
        Self(FIRST_VIRTUAL_WINDOW_ID)
    }
}

#[derive(Component, Default)]
pub(super) struct LastFocusedExtensionWindow(pub(super) Option<i32>);

#[derive(Component)]
pub(super) struct VirtualExtensionWindow;

#[derive(Component, Clone, Copy, Debug)]
pub(super) struct VirtualWindowHost(pub(super) i32);

#[derive(Component, Clone, Debug)]
pub(super) struct VirtualPopupUrl(pub(super) String);

#[derive(Component, Clone, Debug)]
pub(super) struct VirtualWindowOwner(pub(super) String);

#[derive(Clone, Debug, Default)]
pub(super) struct WindowQueryOptions {
    pub(super) populate: bool,
    pub(super) window_types: Option<Vec<String>>,
}

pub(super) struct WindowQueryMatch<'a>(
    pub(super) &'a WindowQueryOptions,
    pub(super) &'a ExtensionWindowSnapshot,
);

impl From<WindowQueryMatch<'_>> for bool {
    fn from(WindowQueryMatch(options, window): WindowQueryMatch<'_>) -> Self {
        let Some(types) = options.window_types.as_ref() else {
            return true;
        };
        types
            .iter()
            .any(|window_type| window_type == &window.window_type)
    }
}

impl<'de> Deserialize<'de> for WindowQueryOptions {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let map = serde_json::Map::<String, serde_json::Value>::deserialize(deserializer)?;
        let populate = map
            .get("populate")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        let window_types = map
            .get("windowTypes")
            .and_then(serde_json::Value::as_array)
            .map(|entries| {
                entries
                    .iter()
                    .filter_map(serde_json::Value::as_str)
                    .map(str::to_string)
                    .collect()
            });
        Ok(Self {
            populate,
            window_types,
        })
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct WindowUpdateInfo {
    pub(super) left: Option<i32>,
    pub(super) top: Option<i32>,
    pub(super) width: Option<u32>,
    pub(super) height: Option<u32>,
    pub(super) focused: Option<bool>,
    pub(super) draw_attention: Option<bool>,
    pub(super) state: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WindowUpdateFields {
    #[serde(default)]
    left: Option<i32>,
    #[serde(default)]
    top: Option<i32>,
    #[serde(default)]
    width: Option<u32>,
    #[serde(default)]
    height: Option<u32>,
    #[serde(default)]
    focused: Option<bool>,
    #[serde(default)]
    draw_attention: Option<bool>,
    #[serde(default)]
    state: Option<String>,
}

impl<'de> Deserialize<'de> for WindowUpdateInfo {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let map = serde_json::Map::<String, serde_json::Value>::deserialize(deserializer)?;
        let fields: WindowUpdateFields = serde_json::from_value(serde_json::Value::Object(map))
            .map_err(serde::de::Error::custom)?;
        Ok(Self {
            left: fields.left,
            top: fields.top,
            width: fields.width,
            height: fields.height,
            focused: fields.focused,
            draw_attention: fields.draw_attention,
            state: fields.state,
        })
    }
}

#[derive(Message, Clone, Debug, Default, PartialEq, Eq)]
pub struct UpdateHostWindowRequest {
    pub window_id: i32,
    pub left: Option<i32>,
    pub top: Option<i32>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub focused: Option<bool>,
    pub draw_attention: Option<bool>,
    pub state: Option<String>,
}

pub(super) struct ValidWindowState<'a>(pub(super) &'a str);

impl TryFrom<ValidWindowState<'_>> for () {
    type Error = ExtensionApiError;

    fn try_from(ValidWindowState(state): ValidWindowState<'_>) -> Result<Self, Self::Error> {
        if matches!(state, "normal" | "minimized" | "maximized" | "fullscreen") {
            Ok(())
        } else {
            Err(ExtensionApiError::from((
                "invalid_arguments",
                "window state is invalid",
            )))
        }
    }
}

pub(super) struct WindowUpdatePatch<'a>(pub(super) &'a UpdateHostWindowRequest);

impl TryFrom<WindowUpdatePatch<'_>> for () {
    type Error = ExtensionApiError;

    fn try_from(WindowUpdatePatch(patch): WindowUpdatePatch<'_>) -> Result<Self, Self::Error> {
        if patch
            .width
            .is_some_and(|width| width == 0 || width > MAX_WINDOW_DIMENSION)
            || patch
                .height
                .is_some_and(|height| height == 0 || height > MAX_WINDOW_DIMENSION)
        {
            return Err(ExtensionApiError::from((
                "invalid_arguments",
                "window width and height must be between 1 and 16384",
            )));
        }
        let Some(state) = patch.state.as_deref() else {
            return Ok(());
        };
        <()>::try_from(ValidWindowState(state))?;
        if state != "normal"
            && (patch.left.is_some()
                || patch.top.is_some()
                || patch.width.is_some()
                || patch.height.is_some())
        {
            return Err(ExtensionApiError::from((
                "invalid_arguments",
                "window bounds cannot be combined with this state",
            )));
        }
        if state == "minimized" && patch.focused == Some(true) {
            return Err(ExtensionApiError::from((
                "invalid_arguments",
                "a minimized window cannot be focused",
            )));
        }
        if matches!(state, "fullscreen" | "maximized") && patch.focused == Some(false) {
            return Err(ExtensionApiError::from((
                "invalid_arguments",
                "a fullscreen or maximized window cannot be unfocused",
            )));
        }
        Ok(())
    }
}

pub(super) struct ApplyWindowPatch<'a>(
    pub(super) &'a UpdateHostWindowRequest,
    pub(super) &'a mut ExtensionWindowSnapshot,
);

impl From<ApplyWindowPatch<'_>> for () {
    fn from(ApplyWindowPatch(patch, window): ApplyWindowPatch<'_>) -> Self {
        if let Some(left) = patch.left {
            window.left = left;
        }
        if let Some(top) = patch.top {
            window.top = top;
        }
        if let Some(width) = patch.width {
            window.width = width as i32;
        }
        if let Some(height) = patch.height {
            window.height = height as i32;
        }
        if let Some(focused) = patch.focused {
            window.focused = focused;
        }
        if let Some(state) = &patch.state {
            window.state.clone_from(state);
        }
    }
}

pub(super) struct ApplyVirtualWindowPatch<'a>(
    pub(super) &'a UpdateHostWindowRequest,
    pub(super) &'a mut VirtualWindowSnapshot,
);

impl From<ApplyVirtualWindowPatch<'_>> for () {
    fn from(ApplyVirtualWindowPatch(patch, window): ApplyVirtualWindowPatch<'_>) -> Self {
        if let Some(left) = patch.left {
            window.left = left;
        }
        if let Some(top) = patch.top {
            window.top = top;
        }
        if let Some(width) = patch.width {
            window.width = width as i32;
        }
        if let Some(height) = patch.height {
            window.height = height as i32;
        }
        if let Some(focused) = patch.focused {
            window.focused = focused;
        }
        if let Some(state) = &patch.state {
            window.state.clone_from(state);
        }
    }
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct OpenExtensionWindowRequest {
    pub window_id: i32,
    pub host_window_id: Option<i32>,
    pub extension_id: String,
    pub urls: Vec<Option<String>>,
    pub window_type: String,
}
