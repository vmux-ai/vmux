use std::collections::HashSet;

use serde_json::Value;

use crate::protocol::{ApiRequest, ExtensionApiError};

use super::super::bridge::BridgeAuthorization;
use super::super::model::ExtensionModel;
use super::{
    ExtensionWindowSequence, VirtualWindowTabSync, VirtualWindowTabView, VirtualWindowView,
    VirtualWindows,
};

impl VirtualWindows<'_, '_> {
    pub(super) fn get_last_focused(
        &mut self,
        request: &ApiRequest,
        model: &ExtensionModel,
        authorization: &BridgeAuthorization,
    ) -> Result<Value, ExtensionApiError> {
        let caller_id = request.caller_context.extension_id();
        let own_focused = || {
            self.windows
                .iter()
                .filter(|(e, _, s, ..)| s.focused && self.is_owned_by(*e, caller_id))
                .map(|(_, wid, ..)| wid.0)
                .min()
        };
        let id = self
            .last_focused
            .0
            .filter(|id| self.contains_id_for(*id, caller_id, model))
            .or_else(own_focused)
            .or_else(|| Self::focused_host_id(model))
            .or_else(|| model.windows.first().map(|window| window.id))
            .unwrap_or(ExtensionWindowSequence::FALLBACK_HOST_ID);
        self.value_by_id(id, request.argument(0), model, request, authorization)
    }

    pub(super) fn get_all(
        &mut self,
        request: &ApiRequest,
        model: &ExtensionModel,
        authorization: &BridgeAuthorization,
    ) -> Result<Value, ExtensionApiError> {
        let options = request.argument(0);
        let populate = options
            .and_then(|o| o.get("populate").and_then(Value::as_bool))
            .unwrap_or(false);
        let caller_id = request.caller_context.extension_id();
        let mut ordered: Vec<_> = self
            .windows
            .iter()
            .filter(|(entity, ..)| self.is_owned_by(*entity, caller_id))
            .map(|(entity, wid, ..)| (wid.0, entity))
            .collect();
        ordered.sort_unstable_by_key(|(id, _)| *id);
        let mut claimed = HashSet::new();
        let mut focused_hosts = HashSet::new();
        let mut virtual_values = Vec::new();
        for (_, entity) in ordered {
            let Ok((_, wid, snapshot, host, urls, popup_url, mut tabs)) =
                self.windows.get_mut(entity)
            else {
                continue;
            };
            VirtualWindowTabSync(&mut tabs).refresh(
                wid.0,
                &urls.0,
                popup_url.is_some(),
                model,
                &mut claimed,
            );
            if snapshot.focused
                && let Some(host) = host
            {
                focused_hosts.insert(host.0);
            }
            let materialized = VirtualWindowView(&snapshot).to_snapshot(wid.0);
            if VirtualWindowView::matches_type(&materialized, options) {
                virtual_values.push(VirtualWindowView::disclosed_value(
                    &materialized,
                    VirtualWindowTabView(&tabs).snapshots(model),
                    populate,
                    request,
                    authorization,
                ));
            }
        }
        let mut values = Vec::new();
        for window in &model.windows {
            if !VirtualWindowView::matches_type(window, options) {
                continue;
            }
            let mut window = window.clone();
            if focused_hosts.contains(&window.id) {
                window.focused = true;
            }
            let mut tabs = Vec::new();
            for tab in &model.tabs {
                if tab.window_id == window.id && !claimed.contains(&tab.id) {
                    tabs.push(tab.clone());
                }
            }
            values.push(VirtualWindowView::disclosed_value(
                &window,
                tabs,
                populate,
                request,
                authorization,
            ));
        }
        values.extend(virtual_values);
        Ok(Value::Array(values))
    }
}
