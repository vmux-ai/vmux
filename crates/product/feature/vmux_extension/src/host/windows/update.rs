use serde_json::Value;

use crate::protocol::{ApiRequest, ExtensionApiError};

use super::super::bridge::BridgeAuthorization;
use super::super::model::ExtensionModel;
use super::{VirtualWindowView, VirtualWindows, WindowUpdatePatch, WindowUpdateSpec};

impl VirtualWindows<'_, '_> {
    pub(super) fn update(
        &mut self,
        request: &ApiRequest,
        model: &ExtensionModel,
        authorization: &BridgeAuthorization,
    ) -> Result<Value, ExtensionApiError> {
        let requested_id = request
            .argument(0)
            .and_then(Value::as_i64)
            .and_then(|id| i32::try_from(id).ok())
            .ok_or_else(|| ExtensionApiError::new("invalid_arguments", "windowId is required"))?;
        let update_value = request
            .argument(1)
            .ok_or_else(|| ExtensionApiError::new("invalid_arguments", "updateInfo is required"))?;
        let id = self.resolve_id(requested_id, &request.caller_context, model)?;
        let update = WindowUpdateSpec(update_value).parse(id)?;
        if let Some(target) = self
            .windows
            .iter()
            .find_map(|(entity, wid, ..)| (wid.0 == id).then_some(entity))
        {
            if self
                .owners
                .get(target)
                .is_ok_and(|owner| owner.0 != request.caller_context.extension_id())
            {
                return Err(ExtensionApiError::new(
                    "window_not_found",
                    "window is unavailable",
                ));
            }
            return Ok(self.update_virtual(target, id, &update, model, request, authorization));
        }
        let before = model
            .windows
            .iter()
            .find(|window| window.id == id)
            .cloned()
            .ok_or_else(|| ExtensionApiError::new("window_not_found", "window is unavailable"))?;
        let mut after = before.clone();
        WindowUpdatePatch(&update).apply_to(&mut after);
        if update.focused == Some(true) {
            self.last_focused.0 = Some(id);
        }
        for event in VirtualWindowView::events_since(&before, &after) {
            self.events.write(event);
        }
        let mut tabs = Vec::new();
        for tab in &model.tabs {
            if tab.window_id == id {
                tabs.push(tab.clone());
            }
        }
        let result = VirtualWindowView::disclosed_value(&after, tabs, true, request, authorization);
        self.update_host_window.write(update);
        Ok(result)
    }
}
