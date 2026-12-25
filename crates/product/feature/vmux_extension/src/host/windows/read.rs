use std::collections::HashSet;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use serde::Deserialize;
use serde_json::Value;

use crate::protocol::{ApiRequest, ExtensionApiError};

use super::super::bridge::BridgeAuthorization;
use super::super::method::{
    ExtensionApiSet, ExtensionMethodPlugin, ExtensionRequest, ExtensionResponse,
};
use super::super::model::{ExtensionModel, ExtensionWindowId, ExtensionWindowSnapshot};
use super::resolve::WindowLookup;
use super::{VirtualExtensionWindow, VirtualWindowTabs, WindowQueryOptions, WindowUrlMatch};

pub(super) struct ReadPlugin;

impl Plugin for ReadPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ExtensionMethodPlugin::<GetMethod>::default(),
            ExtensionMethodPlugin::<GetCurrentMethod>::default(),
        ))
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
    pub(super) tabs: Query<
        'w,
        's,
        (
            Entity,
            &'static ExtensionWindowId,
            &'static mut VirtualWindowTabs,
        ),
        With<VirtualExtensionWindow>,
    >,
}

impl WindowRead<'_, '_> {
    pub(super) fn refresh_tabs(
        &mut self,
        entity: Entity,
        window_id: i32,
        urls: &[String],
        has_popup: bool,
        model: &ExtensionModel,
        claimed: &mut HashSet<i32>,
    ) -> bool {
        let Ok((_, _, mut tabs)) = self.tabs.get_mut(entity) else {
            return false;
        };
        tabs.0
            .retain(|id| model.tabs.iter().any(|tab| tab.id == *id));
        claimed.extend(tabs.0.iter().copied());
        for tab in &model.tabs {
            if tab.window_id == window_id && !claimed.contains(&tab.id) {
                tabs.0.push(tab.id);
                claimed.insert(tab.id);
            }
        }
        for url in urls.iter().skip(usize::from(has_popup)) {
            if let Some(tab) = model.tabs.iter().find(|tab| {
                !claimed.contains(&tab.id)
                    && !tabs.1.contains(&tab.id)
                    && WindowUrlMatch(url).same_document(&tab.url)
            }) {
                tabs.0.push(tab.id);
                claimed.insert(tab.id);
            }
        }
        tabs.0.sort_unstable();
        tabs.0.dedup();
        true
    }

    pub(super) fn value_by_id(
        &mut self,
        id: i32,
        options: Option<&WindowQueryOptions>,
        model: &ExtensionModel,
        request: &ApiRequest,
        authorization: &BridgeAuthorization,
    ) -> Result<Value, ExtensionApiError> {
        let not_found = |msg| ExtensionApiError::new("window_not_found", msg);
        let populate = options.is_some_and(|options| options.populate);
        let mut claimed: HashSet<i32> = self
            .tabs
            .iter()
            .filter(|(_, wid, _)| wid.0 != id)
            .flat_map(|(_, _, tabs)| tabs.0.iter().copied())
            .collect();
        if let Some((entity, _, snapshot, urls, owner, _, popup_url)) =
            self.lookup.windows.iter().find(|(_, wid, ..)| wid.0 == id)
        {
            if !owner.is_some_and(|owner| owner.0 == request.caller_context.extension_id()) {
                return Err(not_found("extension window is unavailable"));
            }
            let (urls, snapshot, has_popup) =
                (urls.0.clone(), snapshot.clone(), popup_url.is_some());
            if !self.refresh_tabs(entity, id, &urls, has_popup, model, &mut claimed) {
                return Err(not_found("extension window is unavailable"));
            }
            let materialized = ExtensionWindowSnapshot::from((&snapshot, id));
            if options.is_some_and(|options| !options.matches_window(&materialized)) {
                return Err(not_found("window type is filtered out"));
            }
            let tab_snapshots = self.tabs.get(entity).map_or_else(
                |_| Vec::new(),
                |(_, _, tabs)| {
                    tabs.0
                        .iter()
                        .filter_map(|tab_id| model.tabs.iter().find(|t| t.id == *tab_id).cloned())
                        .collect()
                },
            );
            return Ok(materialized.disclosed_value(
                tab_snapshots,
                populate,
                request,
                authorization,
            ));
        }
        let window = model
            .windows
            .iter()
            .find(|window| window.id == id)
            .cloned()
            .unwrap_or_else(|| ExtensionWindowSnapshot::fallback(id));
        if options.is_some_and(|options| !options.matches_window(&window)) {
            return Err(not_found("window type is filtered out"));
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
