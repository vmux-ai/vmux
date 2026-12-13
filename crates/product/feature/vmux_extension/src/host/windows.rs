use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use serde_json::{Map, Value};

use crate::protocol::{ApiRequest, ExtensionApiError};

use super::bridge::BridgeAuthorization;
use super::manager_page::popup;
use super::model::{
    ExtensionModel, ExtensionModelEvent, ExtensionWindowId, ExtensionWindowSnapshot,
    VirtualWindowModelEvent,
};
use snapshot::{VirtualWindowSnapshot, VirtualWindowView};
pub use urls::CloseExtensionWindowRequest;
use urls::{
    CloseWindowMatch, VirtualWindowTabSync, VirtualWindowTabView, VirtualWindowTabs,
    VirtualWindowUrls, WindowUrlMatch,
};

mod create;
mod create_spec;
mod lifecycle;
mod list;
mod read;
mod remove;
mod resolve;
mod snapshot;
#[cfg(test)]
mod tests;
mod update;
mod urls;
mod virtual_mutate;

pub(crate) struct ExtensionWindowsPlugin;

impl Plugin for ExtensionWindowsPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<OpenExtensionWindowRequest>()
            .add_message::<CloseExtensionWindowRequest>()
            .add_message::<UpdateHostWindowRequest>()
            .add_message::<VirtualWindowModelEvent>()
            .add_plugins(lifecycle::LifecyclePlugin);
    }
}

#[derive(SystemSet, Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(super) struct WindowRequestSet;

pub const WINDOW_ID_NONE: i32 = -1;
pub const WINDOW_ID_CURRENT: i32 = -2;

#[derive(Component)]
struct ExtensionWindowSequence(i32);

impl ExtensionWindowSequence {
    const FIRST_ID: i32 = 1_000_000_000;
    const FALLBACK_HOST_ID: i32 = 1;
}

impl Default for ExtensionWindowSequence {
    fn default() -> Self {
        Self(Self::FIRST_ID)
    }
}

#[derive(Component, Default)]
struct LastFocusedExtensionWindow(Option<i32>);

#[derive(Component)]
struct VirtualExtensionWindow;

#[derive(Component, Clone, Copy, Debug)]
struct VirtualWindowHost(i32);

#[derive(Component, Clone, Debug)]
struct VirtualPopupUrl(String);

#[derive(Component, Clone, Debug)]
struct VirtualWindowOwner(String);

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

struct WindowUpdateSpec<'a>(&'a Value);

impl WindowUpdateSpec<'_> {
    fn parse(&self, window_id: i32) -> Result<UpdateHostWindowRequest, ExtensionApiError> {
        let Some(fields) = self.0.as_object() else {
            return Err(ExtensionApiError::new(
                "invalid_arguments",
                "updateInfo is invalid",
            ));
        };
        let left = Self::optional_i32(fields, "left")?;
        let top = Self::optional_i32(fields, "top")?;
        let width = Self::optional_u32(fields, "width")?;
        let height = Self::optional_u32(fields, "height")?;
        let focused = Self::optional_bool(fields, "focused")?;
        let draw_attention = Self::optional_bool(fields, "drawAttention")?;
        let state = Self::optional_string(fields, "state")?;
        let update = UpdateHostWindowRequest {
            window_id,
            left,
            top,
            width,
            height,
            focused,
            draw_attention,
            state,
        };
        WindowUpdatePatch(&update).validate()?;
        Ok(update)
    }

    fn optional_i32(
        fields: &Map<String, Value>,
        key: &str,
    ) -> Result<Option<i32>, ExtensionApiError> {
        match fields.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(value) => value
                .as_i64()
                .and_then(|value| i32::try_from(value).ok())
                .map(Some)
                .ok_or_else(|| {
                    ExtensionApiError::new("invalid_arguments", "updateInfo is invalid")
                }),
        }
    }

    fn optional_u32(
        fields: &Map<String, Value>,
        key: &str,
    ) -> Result<Option<u32>, ExtensionApiError> {
        match fields.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(value) => value
                .as_u64()
                .and_then(|value| u32::try_from(value).ok())
                .map(Some)
                .ok_or_else(|| {
                    ExtensionApiError::new("invalid_arguments", "updateInfo is invalid")
                }),
        }
    }

    fn optional_bool(
        fields: &Map<String, Value>,
        key: &str,
    ) -> Result<Option<bool>, ExtensionApiError> {
        match fields.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(value) => value.as_bool().map(Some).ok_or_else(|| {
                ExtensionApiError::new("invalid_arguments", "updateInfo is invalid")
            }),
        }
    }

    fn optional_string(
        fields: &Map<String, Value>,
        key: &str,
    ) -> Result<Option<String>, ExtensionApiError> {
        match fields.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(value) => value
                .as_str()
                .map(|value| Some(value.to_string()))
                .ok_or_else(|| {
                    ExtensionApiError::new("invalid_arguments", "updateInfo is invalid")
                }),
        }
    }
}

struct WindowUpdatePatch<'a>(&'a UpdateHostWindowRequest);

const MAX_WINDOW_DIMENSION: u32 = 16_384;

impl WindowUpdatePatch<'_> {
    fn validate(&self) -> Result<(), ExtensionApiError> {
        if self
            .0
            .width
            .is_some_and(|width| width == 0 || width > MAX_WINDOW_DIMENSION)
            || self
                .0
                .height
                .is_some_and(|height| height == 0 || height > MAX_WINDOW_DIMENSION)
        {
            return Err(ExtensionApiError::new(
                "invalid_arguments",
                "window width and height must be between 1 and 16384",
            ));
        }
        let Some(state) = self.0.state.as_deref() else {
            return Ok(());
        };
        Self::validate_state(state)?;
        if state != "normal"
            && (self.0.left.is_some()
                || self.0.top.is_some()
                || self.0.width.is_some()
                || self.0.height.is_some())
        {
            return Err(ExtensionApiError::new(
                "invalid_arguments",
                "window bounds cannot be combined with this state",
            ));
        }
        if state == "minimized" && self.0.focused == Some(true) {
            return Err(ExtensionApiError::new(
                "invalid_arguments",
                "a minimized window cannot be focused",
            ));
        }
        if matches!(state, "fullscreen" | "maximized") && self.0.focused == Some(false) {
            return Err(ExtensionApiError::new(
                "invalid_arguments",
                "a fullscreen or maximized window cannot be unfocused",
            ));
        }
        Ok(())
    }

    fn apply_to(&self, window: &mut ExtensionWindowSnapshot) {
        if let Some(left) = self.0.left {
            window.left = left;
        }
        if let Some(top) = self.0.top {
            window.top = top;
        }
        if let Some(width) = self.0.width {
            window.width = width as i32;
        }
        if let Some(height) = self.0.height {
            window.height = height as i32;
        }
        if let Some(focused) = self.0.focused {
            window.focused = focused;
        }
        if let Some(state) = &self.0.state {
            window.state.clone_from(state);
        }
    }

    fn apply_to_virtual(&self, window: &mut VirtualWindowSnapshot) {
        if let Some(left) = self.0.left {
            window.left = left;
        }
        if let Some(top) = self.0.top {
            window.top = top;
        }
        if let Some(width) = self.0.width {
            window.width = width as i32;
        }
        if let Some(height) = self.0.height {
            window.height = height as i32;
        }
        if let Some(focused) = self.0.focused {
            window.focused = focused;
        }
        if let Some(state) = &self.0.state {
            window.state.clone_from(state);
        }
    }

    fn validate_state(state: &str) -> Result<(), ExtensionApiError> {
        if matches!(state, "normal" | "minimized" | "maximized" | "fullscreen") {
            Ok(())
        } else {
            Err(ExtensionApiError::new(
                "invalid_arguments",
                "window state is invalid",
            ))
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

#[derive(SystemParam)]
pub(super) struct VirtualWindows<'w, 's> {
    sequence: Single<'w, 's, &'static mut ExtensionWindowSequence>,
    last_focused: Single<'w, 's, &'static mut LastFocusedExtensionWindow>,
    windows: Query<
        'w,
        's,
        (
            Entity,
            &'static ExtensionWindowId,
            &'static mut VirtualWindowSnapshot,
            Option<&'static VirtualWindowHost>,
            &'static VirtualWindowUrls,
            Option<&'static VirtualPopupUrl>,
            &'static mut VirtualWindowTabs,
        ),
        With<VirtualExtensionWindow>,
    >,
    owners: Query<'w, 's, &'static VirtualWindowOwner, With<VirtualExtensionWindow>>,
    open_window: MessageWriter<'w, OpenExtensionWindowRequest>,
    close_window: MessageWriter<'w, CloseExtensionWindowRequest>,
    update_host_window: MessageWriter<'w, UpdateHostWindowRequest>,
    events: MessageWriter<'w, ExtensionModelEvent>,
    virtual_events: MessageWriter<'w, VirtualWindowModelEvent>,
    commands: Commands<'w, 's>,
}

impl VirtualWindows<'_, '_> {
    pub(super) fn emit_virtual_event(&mut self, owner: &str, event: ExtensionModelEvent) {
        self.virtual_events.write(VirtualWindowModelEvent {
            owner: owner.to_string(),
            event,
        });
    }

    pub(super) fn focus_popup(&mut self, id: i32) {
        let Some((entity, _, snapshot, _, _, _, _)) =
            self.windows.iter().find(|(_, wid, ..)| wid.0 == id)
        else {
            return;
        };
        let owner = self.owners.get(entity).ok().map(|o| o.0.clone());
        let changed = self.last_focused.0 != Some(id) || !snapshot.focused;
        for (_, wid, mut window, ..) in &mut self.windows {
            window.focused = wid.0 == id;
        }
        self.last_focused.0 = Some(id);
        if changed {
            let event = ExtensionModelEvent::WindowFocusChanged { window_id: id };
            if let Some(owner) = owner {
                self.emit_virtual_event(&owner, event);
            } else {
                self.events.write(event);
            }
        }
    }

    pub(super) fn next_window_id(&mut self) -> i32 {
        let id = self.sequence.0;
        self.sequence.0 = id.saturating_add(1).max(ExtensionWindowSequence::FIRST_ID);
        id
    }

    pub(super) fn is_owned_by(&self, entity: Entity, caller_id: &str) -> bool {
        self.owners
            .get(entity)
            .is_ok_and(|owner| owner.0 == caller_id)
    }

    pub(super) fn register_popup(&mut self, url: String, host: &ExtensionWindowSnapshot) -> i32 {
        let id = self.next_window_id();
        for (_, _, mut window, ..) in &mut self.windows {
            window.focused = false;
        }
        self.last_focused.0 = Some(id);
        let mut window = host.clone();
        window.id = id;
        window.window_type = "popup".into();
        window.focused = true;
        let owner = url::Url::parse(&url)
            .ok()
            .filter(|parsed| parsed.scheme() == "chrome-extension")
            .and_then(|parsed| parsed.host_str().map(str::to_string));
        let mut entity = self.commands.spawn((
            Name::new("Extension window"),
            VirtualExtensionWindow,
            ExtensionWindowId(id),
            VirtualWindowSnapshot::from_snapshot(&window),
            VirtualWindowHost(host.id),
            VirtualWindowUrls(vec![url.clone()]),
            VirtualPopupUrl(url),
            VirtualWindowTabs::default(),
        ));
        if let Some(extension_id) = owner.as_deref() {
            entity.insert(VirtualWindowOwner(extension_id.to_string()));
        }
        if let Some(extension_id) = owner.as_deref() {
            self.emit_virtual_event(extension_id, ExtensionModelEvent::WindowCreated(window));
            self.emit_virtual_event(
                extension_id,
                ExtensionModelEvent::WindowFocusChanged { window_id: id },
            );
        } else {
            self.events
                .write(ExtensionModelEvent::WindowCreated(window));
            self.events
                .write(ExtensionModelEvent::WindowFocusChanged { window_id: id });
        }
        id
    }

    pub(super) fn dismiss_popup(&mut self, id: i32, model: &ExtensionModel) {
        let Some((entity, _, snapshot, host, ..)) =
            self.windows.iter().find(|(_, wid, ..)| wid.0 == id)
        else {
            return;
        };
        let owner = self.owners.get(entity).ok().map(|o| o.0.clone());
        let focused = snapshot.focused;
        let host_window_id = host.map(|host| host.0);
        self.commands.entity(entity).despawn();
        if let Some(owner) = owner.as_deref() {
            self.emit_virtual_event(owner, ExtensionModelEvent::WindowRemoved { window_id: id });
        } else {
            self.events
                .write(ExtensionModelEvent::WindowRemoved { window_id: id });
        }
        if focused {
            let fallback = Self::focus_fallback(host_window_id, model);
            self.last_focused.0 = (fallback >= 0).then_some(fallback);
            let event = ExtensionModelEvent::WindowFocusChanged {
                window_id: fallback,
            };
            if let Some(owner) = owner.as_deref() {
                self.emit_virtual_event(owner, event);
            } else {
                self.events.write(event);
            }
        }
    }

    pub(super) fn has_popup(&self, id: i32, extension_id: &str) -> bool {
        self.windows
            .iter()
            .find(|(_, wid, ..)| wid.0 == id)
            .is_some_and(|(_, _, snapshot, _, _, popup_url, _)| {
                snapshot.window_type == "popup"
                    && popup_url.is_some_and(|url| popup::PopupUrl(&url.0).owned_by(extension_id))
            })
    }

    pub(super) fn dispatch(
        &mut self,
        request: &ApiRequest,
        model: &ExtensionModel,
        authorization: &BridgeAuthorization,
    ) -> Result<(Value, bool), ExtensionApiError> {
        match request.method.as_str() {
            "get" => self
                .get(request, model, authorization)
                .map(|value| (value, false)),
            "getCurrent" => self
                .get_current(request, model, authorization)
                .map(|value| (value, false)),
            "getLastFocused" => self
                .get_last_focused(request, model, authorization)
                .map(|value| (value, false)),
            "getAll" => self
                .get_all(request, model, authorization)
                .map(|value| (value, false)),
            "create" => self
                .create(request, model, authorization)
                .map(|value| (value, true)),
            "update" => self
                .update(request, model, authorization)
                .map(|value| (value, false)),
            "remove" => self.remove(request, model).map(|value| (value, true)),
            _ => Err(ExtensionApiError::new(
                "unsupported_api",
                format!("windows.{} is not supported", request.method),
            )),
        }
    }
}
