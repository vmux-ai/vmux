use std::collections::HashSet;

use serde_json::Value;

use crate::protocol::{ApiRequest, ExtensionApiError};

use super::super::bridge::BridgeAuthorization;
use super::super::model::ExtensionModel;
use super::{VirtualWindowTabSync, VirtualWindowTabView, VirtualWindowView, VirtualWindows};

struct HostWindowRead<'a>(&'a ExtensionModel);

impl HostWindowRead<'_> {
    fn value(
        self,
        id: i32,
        options: Option<&Value>,
        populate: bool,
        request: &ApiRequest,
        authorization: &BridgeAuthorization,
    ) -> Result<Value, ExtensionApiError> {
        let fallback;
        let window = match self.0.windows.iter().find(|window| window.id == id) {
            Some(window) => window,
            None => {
                fallback = VirtualWindowView::fallback(id);
                &fallback
            }
        };
        if !VirtualWindowView::matches_type(window, options) {
            return Err(ExtensionApiError::new(
                "window_not_found",
                "window type is filtered out",
            ));
        }
        let tabs = self
            .0
            .tabs
            .iter()
            .filter(|tab| tab.window_id == id)
            .cloned()
            .collect();
        Ok(VirtualWindowView::disclosed_value(
            window,
            tabs,
            populate,
            request,
            authorization,
        ))
    }
}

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
        let mut claimed: HashSet<i32> = self
            .windows
            .iter()
            .filter(|(_, wid, ..)| wid.0 != id)
            .flat_map(|(_, _, _, _, _, _, tabs)| tabs.0.iter().copied())
            .collect();
        if let Some((entity, _, snapshot, _, urls, popup_url, mut tabs)) =
            self.windows.iter_mut().find(|(_, wid, ..)| wid.0 == id)
        {
            if !self
                .owners
                .get(entity)
                .is_ok_and(|o| o.0 == request.caller_context.extension_id())
            {
                return Err(ExtensionApiError::new(
                    "window_not_found",
                    "extension window is unavailable",
                ));
            }
            VirtualWindowTabSync(&mut tabs).refresh(
                id,
                &urls.0,
                popup_url.is_some(),
                model,
                &mut claimed,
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
        HostWindowRead(model).value(id, options, populate, request, authorization)
    }
}
