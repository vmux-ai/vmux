use bevy_ecs::prelude::*;
use serde_json::Value;

use crate::protocol::{ApiRequest, ExtensionApiError};

use super::super::bridge::BridgeAuthorization;
use super::super::manager_page::popup;
use super::super::model::{ExtensionModel, ExtensionModelEvent, ExtensionWindowId};
use super::{
    OpenExtensionWindowRequest, VirtualExtensionWindow, VirtualPopupUrl, VirtualWindowHost,
    VirtualWindowSnapshot, VirtualWindowTabs, VirtualWindowUrls, VirtualWindowView, VirtualWindows,
};

const MAX_WINDOWS_PER_EXTENSION: usize = 16;

impl VirtualWindows<'_, '_> {
    pub(super) fn create(
        &mut self,
        request: &ApiRequest,
        model: &ExtensionModel,
        authorization: &BridgeAuthorization,
    ) -> Result<Value, ExtensionApiError> {
        let fields = request
            .argument(0)
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let extension_id = request.caller_context.extension_id();
        Self::validate_create_fields(&fields)?;
        let active_count = self
            .owners
            .iter()
            .filter(|owner| owner.0 == extension_id)
            .count();
        if active_count >= MAX_WINDOWS_PER_EXTENSION {
            return Err(ExtensionApiError::new(
                "window_limit",
                "too many extension windows",
            ));
        }
        let urls = Self::parse_create_urls(&fields, extension_id)?;
        let base = model
            .windows
            .iter()
            .find(|window| window.focused)
            .or_else(|| model.windows.first());
        let focused = fields
            .get("focused")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let window_type = fields
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("normal");
        let state = fields
            .get("state")
            .and_then(Value::as_str)
            .unwrap_or("normal");
        let id = self.next_window_id();
        if focused {
            for (_, _, mut entry, ..) in &mut self.windows {
                entry.focused = false;
            }
            self.last_focused.0 = Some(id);
        }
        let window = Self::build_created_snapshot(&fields, base, id, focused, window_type, state);
        let result =
            VirtualWindowView::disclosed_value(&window, Vec::new(), true, request, authorization);
        let preexisting_tabs = model.tabs.iter().map(|tab| tab.id).collect();
        let mut entity = self.commands.spawn((
            Name::new("Extension window"),
            VirtualExtensionWindow,
            ExtensionWindowId(id),
            super::VirtualWindowOwner(extension_id.to_string()),
            VirtualWindowSnapshot::from_snapshot(&window),
            VirtualWindowUrls(urls.clone()),
            VirtualWindowTabs(Vec::new(), preexisting_tabs),
        ));
        if cfg!(target_os = "macos") && window_type == "popup" {
            if let Some(host) = base {
                entity.insert(VirtualWindowHost(host.id));
            }
            if let Some(url) = urls
                .first()
                .filter(|url| popup::PopupUrl(url).owned_by(extension_id))
            {
                entity.insert(VirtualPopupUrl(url.clone()));
            }
        }
        self.emit_virtual_event(extension_id, ExtensionModelEvent::WindowCreated(window));
        if focused {
            self.emit_virtual_event(
                extension_id,
                ExtensionModelEvent::WindowFocusChanged { window_id: id },
            );
        }
        let open_urls = if urls.is_empty() {
            vec![None]
        } else {
            urls.into_iter().map(Some).collect()
        };
        self.open_window.write(OpenExtensionWindowRequest {
            window_id: id,
            host_window_id: base.map(|window| window.id),
            extension_id: extension_id.to_string(),
            urls: open_urls,
            window_type: window_type.into(),
        });
        Ok(result)
    }
}
