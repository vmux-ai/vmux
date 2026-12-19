use std::collections::HashSet;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use serde::Deserialize;
use serde_json::Value;

use crate::protocol::{ApiRequest, ExtensionApiError};

use super::super::bridge::BridgeAuthorization;
use super::super::method::{ExtensionApiSet, ExtensionRequest, ExtensionResponse};
use super::super::model::{ExtensionModel, ExtensionWindowId};
use super::resolve::WindowLookup;
use super::{
    VirtualExtensionWindow, VirtualPopupUrl, VirtualWindowTabSync, VirtualWindowTabView,
    VirtualWindowTabs, VirtualWindowView, WindowQueryOptions,
};

pub(super) struct ReadPlugin;

impl Plugin for ReadPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (get, get_current).in_set(ExtensionApiSet::Handle));
    }
}

#[crate::method("windows.get", positional)]
#[derive(Component, Clone, Debug, Deserialize)]
struct GetMethod {
    window_id: i32,
    #[serde(default)]
    options: Option<WindowQueryOptions>,
}

#[crate::method("windows.getCurrent")]
#[derive(Component, Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct GetCurrentMethod {
    populate: bool,
    window_types: Option<Vec<String>>,
}

struct HostWindowRead<'a>(&'a ExtensionModel);

impl HostWindowRead<'_> {
    fn value(
        self,
        id: i32,
        options: Option<&WindowQueryOptions>,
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

#[derive(SystemParam)]
pub(super) struct WindowRead<'w, 's> {
    pub(super) lookup: WindowLookup<'w, 's>,
    tabs: Query<
        'w,
        's,
        (
            Entity,
            &'static ExtensionWindowId,
            Option<&'static VirtualPopupUrl>,
            &'static mut VirtualWindowTabs,
        ),
        With<VirtualExtensionWindow>,
    >,
}

impl WindowRead<'_, '_> {
    pub(super) fn value_by_id(
        &mut self,
        id: i32,
        options: Option<&WindowQueryOptions>,
        model: &ExtensionModel,
        request: &ApiRequest,
        authorization: &BridgeAuthorization,
    ) -> Result<Value, ExtensionApiError> {
        let populate = options.is_some_and(|options| options.populate);
        let mut claimed: HashSet<i32> = self
            .tabs
            .iter()
            .filter(|(_, wid, ..)| wid.0 != id)
            .flat_map(|(_, _, _, tabs)| tabs.0.iter().copied())
            .collect();
        if let Some((entity, _, snapshot, urls, owner)) =
            self.lookup.windows.iter().find(|(_, wid, ..)| wid.0 == id)
        {
            if !owner.is_some_and(|owner| owner.0 == request.caller_context.extension_id()) {
                return Err(ExtensionApiError::new(
                    "window_not_found",
                    "extension window is unavailable",
                ));
            }
            let Ok((_, _, popup_url, mut tabs)) = self.tabs.get_mut(entity) else {
                return Err(ExtensionApiError::new(
                    "window_not_found",
                    "extension window is unavailable",
                ));
            };
            VirtualWindowTabSync(&mut tabs).refresh(
                id,
                &urls.0,
                popup_url.is_some(),
                model,
                &mut claimed,
            );
            let materialized = VirtualWindowView(snapshot).to_snapshot(id);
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

fn get(
    requests: Query<(Entity, &ExtensionRequest, &GetMethod), Added<GetMethod>>,
    model: Single<&ExtensionModel>,
    mut reader: WindowRead,
    mut commands: Commands,
) {
    for (entity, pending, method) in &requests {
        let result = reader
            .lookup
            .resolve_id(method.window_id, &pending.request.caller_context, &model)
            .and_then(|id| reader.lookup.resolve_native_alias(id, &model))
            .and_then(|id| {
                reader.value_by_id(
                    id,
                    method.options.as_ref(),
                    &model,
                    &pending.request,
                    &pending.authorization,
                )
            });
        commands.entity(entity).insert(ExtensionResponse(result));
    }
}

fn get_current(
    requests: Query<(Entity, &ExtensionRequest, &GetCurrentMethod), Added<GetCurrentMethod>>,
    model: Single<&ExtensionModel>,
    mut reader: WindowRead,
    mut commands: Commands,
) {
    for (entity, pending, method) in &requests {
        let options = WindowQueryOptions {
            populate: method.populate,
            window_types: method.window_types.clone(),
        };
        let result = reader
            .lookup
            .current_id(&pending.request.caller_context, &model)
            .ok_or_else(|| {
                ExtensionApiError::new("window_not_found", "current window is unavailable")
            })
            .and_then(|id| {
                reader.value_by_id(
                    id,
                    Some(&options),
                    &model,
                    &pending.request,
                    &pending.authorization,
                )
            });
        commands.entity(entity).insert(ExtensionResponse(result));
    }
}
