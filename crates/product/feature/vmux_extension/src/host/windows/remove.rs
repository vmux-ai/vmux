use std::collections::HashSet;

use serde_json::Value;

use crate::protocol::{ApiRequest, ExtensionApiError};

use super::super::model::{ExtensionModel, ExtensionModelEvent};
use super::{CloseExtensionWindowRequest, VirtualWindowTabSync, VirtualWindows};

impl VirtualWindows<'_, '_> {
    pub(super) fn remove(
        &mut self,
        request: &ApiRequest,
        model: &ExtensionModel,
    ) -> Result<Value, ExtensionApiError> {
        let id = request
            .argument(0)
            .and_then(Value::as_i64)
            .and_then(|id| i32::try_from(id).ok())
            .ok_or_else(|| ExtensionApiError::new("invalid_arguments", "windowId is required"))?;
        let id = self.resolve_id(id, &request.caller_context, model)?;
        let mut claimed: HashSet<i32> = self
            .windows
            .iter()
            .filter(|(_, wid, ..)| wid.0 != id)
            .flat_map(|(_, _, _, _, _, _, tabs)| tabs.0.iter().copied())
            .collect();
        let Some((entity, _, snapshot, host, urls, popup_url, mut tabs)) =
            self.windows.iter_mut().find(|(_, wid, ..)| wid.0 == id)
        else {
            return Err(ExtensionApiError::new(
                "window_not_found",
                "extension window is unavailable",
            ));
        };
        if !self
            .owners
            .get(entity)
            .is_ok_and(|owner| owner.0 == request.caller_context.extension_id())
        {
            return Err(ExtensionApiError::new(
                "window_not_found",
                "extension window is unavailable",
            ));
        }
        let has_popup = popup_url.is_some();
        VirtualWindowTabSync(&mut tabs).refresh(id, &urls.0, has_popup, model, &mut claimed);
        let tab_ids = tabs.0.clone();
        let caller_prefix = format!(
            "chrome-extension://{}/",
            request.caller_context.extension_id()
        );
        let remaining_urls = urls
            .0
            .iter()
            .skip(usize::from(has_popup))
            .filter(|url| url.starts_with(&caller_prefix))
            .cloned()
            .collect();
        let focused = snapshot.focused;
        let host_window_id = host.map(|host| host.0);
        let caller_id = request.caller_context.extension_id();
        self.commands.entity(entity).despawn();
        self.emit_virtual_event(
            caller_id,
            ExtensionModelEvent::WindowRemoved { window_id: id },
        );
        if focused {
            let fallback = Self::focus_fallback(host_window_id, model);
            self.last_focused.0 = (fallback >= 0).then_some(fallback);
            self.emit_virtual_event(
                caller_id,
                ExtensionModelEvent::WindowFocusChanged {
                    window_id: fallback,
                },
            );
        }
        self.close_window.write(CloseExtensionWindowRequest {
            window_id: Some(id),
            tab_ids,
            urls: remaining_urls,
        });
        Ok(Value::Null)
    }
}
