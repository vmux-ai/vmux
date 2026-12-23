use std::collections::HashSet;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use serde::Deserialize;
use serde_json::Value;

use crate::protocol::{ApiRequest, ExtensionApiError};

use super::super::bridge::BridgeAuthorization;
use super::super::method::{
    ExtensionApiSet, ExtensionMethodAppExt, ExtensionRequest, ExtensionResponse,
};
use super::super::model::{ExtensionModel, ExtensionWindowSnapshot};
use super::resolve::WindowLookup;
use super::{VirtualWindowTabsAccess, WindowQueryOptions};

pub(super) struct ReadPlugin;

impl Plugin for ReadPlugin {
    fn build(&self, app: &mut App) {
        app.register_extension_method::<GetMethod>()
            .register_extension_method::<GetCurrentMethod>()
            .add_systems(
                Update,
                (
                    get.pipe(apply_responses)
                        .run_if(any_with_component::<GetMethod>),
                    get_current
                        .pipe(apply_responses)
                        .run_if(any_with_component::<GetCurrentMethod>),
                )
                    .in_set(ExtensionApiSet::Handle),
            );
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
#[serde(transparent)]
struct GetCurrentMethod(WindowQueryOptions);

#[derive(SystemParam)]
pub(super) struct WindowRead<'w, 's> {
    pub(super) lookup: WindowLookup<'w, 's>,
    pub(super) tabs: VirtualWindowTabsAccess<'w, 's>,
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
        let mut claimed = self.tabs.claimed_except(id, &HashSet::new());
        if let Some((entity, _, snapshot, urls, owner, _, popup_url)) =
            self.lookup.windows.iter().find(|(_, wid, ..)| wid.0 == id)
        {
            if !owner.is_some_and(|owner| owner.0 == request.caller_context.extension_id()) {
                return Err(ExtensionApiError::new(
                    "window_not_found",
                    "extension window is unavailable",
                ));
            }
            let has_popup = popup_url.is_some();
            if !self
                .tabs
                .refresh(entity, id, &urls.0, has_popup, model, &mut claimed)
            {
                return Err(ExtensionApiError::new(
                    "window_not_found",
                    "extension window is unavailable",
                ));
            }
            let materialized = ExtensionWindowSnapshot::from((snapshot, id));
            if options.is_some_and(|options| !options.matches_window(&materialized)) {
                return Err(ExtensionApiError::new(
                    "window_not_found",
                    "window type is filtered out",
                ));
            }
            return Ok(materialized.disclosed_value(
                self.tabs.snapshots(entity, model),
                populate,
                request,
                authorization,
            ));
        }
        let fallback;
        let window = match model.windows.iter().find(|window| window.id == id) {
            Some(window) => window,
            None => {
                fallback = ExtensionWindowSnapshot::fallback(id);
                &fallback
            }
        };
        if options.is_some_and(|options| !options.matches_window(window)) {
            return Err(ExtensionApiError::new(
                "window_not_found",
                "window type is filtered out",
            ));
        }
        let tabs = model
            .tabs
            .iter()
            .filter(|tab| tab.window_id == id)
            .cloned()
            .collect();
        Ok(window.disclosed_value(tabs, populate, request, authorization))
    }
}

fn get(
    requests: Query<(Entity, &ExtensionRequest, &GetMethod), Added<GetMethod>>,
    model: Single<&ExtensionModel>,
    mut reader: WindowRead,
) -> Vec<(Entity, Result<Value, ExtensionApiError>)> {
    let mut outcomes = Vec::new();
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
        outcomes.push((entity, result));
    }
    outcomes
}

fn get_current(
    requests: Query<(Entity, &ExtensionRequest, &GetCurrentMethod), Added<GetCurrentMethod>>,
    model: Single<&ExtensionModel>,
    mut reader: WindowRead,
) -> Vec<(Entity, Result<Value, ExtensionApiError>)> {
    let mut outcomes = Vec::new();
    for (entity, pending, method) in &requests {
        let result = reader
            .lookup
            .current_id(&pending.request.caller_context, &model)
            .ok_or_else(|| {
                ExtensionApiError::new("window_not_found", "current window is unavailable")
            })
            .and_then(|id| {
                reader.value_by_id(
                    id,
                    Some(&method.0),
                    &model,
                    &pending.request,
                    &pending.authorization,
                )
            });
        outcomes.push((entity, result));
    }
    outcomes
}

fn apply_responses(
    In(outcomes): In<Vec<(Entity, Result<Value, ExtensionApiError>)>>,
    mut commands: Commands,
) {
    for (entity, response) in outcomes {
        commands.entity(entity).insert(ExtensionResponse(response));
    }
}
