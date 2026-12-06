use std::collections::HashSet;

use serde_json::Value;

use crate::protocol::{ApiRequest, ExtensionApiError};

use super::super::bridge::BridgeAuthorization;
use super::super::model::ExtensionModel;
use super::{VirtualWindowTabSync, VirtualWindowTabView, VirtualWindowView, VirtualWindows};

impl VirtualWindows<'_, '_> {
    pub(super) fn get(
        &mut self,
        request: &ApiRequest,
        model: &ExtensionModel,
        authorization: &BridgeAuthorization,
    ) -> Result<Value, ExtensionApiError> {
        let id = request
            .argument(0)
            .and_then(Value::as_i64)
            .and_then(|id| i32::try_from(id).ok())
            .ok_or_else(|| ExtensionApiError::new("invalid_arguments", "windowId is required"))?;
        let options = request.argument(1);
        let id = self.resolve_id(id, &request.caller_context, model)?;
        let id = self.resolve_native_alias(id, model)?;
        self.value_by_id(id, options, model, request, authorization)
    }

    pub(super) fn get_current(
        &mut self,
        request: &ApiRequest,
        model: &ExtensionModel,
        authorization: &BridgeAuthorization,
    ) -> Result<Value, ExtensionApiError> {
        let id = self
            .current_id(&request.caller_context, model)
            .ok_or_else(|| {
                ExtensionApiError::new("window_not_found", "current window is unavailable")
            })?;
        self.value_by_id(id, request.argument(0), model, request, authorization)
    }

    pub(super) fn value_by_id(
        &mut self,
        id: i32,
        options: Option<&Value>,
        model: &ExtensionModel,
        request: &ApiRequest,
        authorization: &BridgeAuthorization,
    ) -> Result<Value, ExtensionApiError> {
        let populate = options
            .and_then(|options| options.get("populate"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if let Some((_, _, snapshot, _, urls, popup_url, mut tabs)) =
            self.windows.iter_mut().find(|(_, wid, ..)| wid.0 == id)
        {
            VirtualWindowTabSync(&mut tabs).refresh(
                id,
                &urls.0,
                popup_url.is_some(),
                model,
                &mut HashSet::new(),
            );
            let materialized = VirtualWindowView(&snapshot).to_snapshot(id);
            if !VirtualWindowView::matches_type(&materialized, options) {
                return Err(ExtensionApiError::new(
                    "window_not_found",
                    "window type is filtered out",
                ));
            }
            return Ok(VirtualWindowView::disclosed_value(
                &materialized,
                VirtualWindowTabView(&tabs).snapshots(model),
                populate,
                request,
                authorization,
            ));
        }
        let fallback;
        let window = if let Some(window) = model.windows.iter().find(|window| window.id == id) {
            window
        } else {
            fallback = VirtualWindowView::fallback(id);
            &fallback
        };
        if !VirtualWindowView::matches_type(window, options) {
            return Err(ExtensionApiError::new(
                "window_not_found",
                "window type is filtered out",
            ));
        }
        let mut tabs = Vec::new();
        for tab in &model.tabs {
            if tab.window_id == id {
                tabs.push(tab.clone());
            }
        }
        Ok(VirtualWindowView::disclosed_value(
            window,
            tabs,
            populate,
            request,
            authorization,
        ))
    }
}
