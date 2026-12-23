use std::collections::HashSet;

use bevy::prelude::*;
use serde::Deserialize;
use serde_json::Value;

use super::super::method::{
    ExtensionApiSet, ExtensionMethodAppExt, ExtensionRequest, ExtensionResponse,
};
use super::super::model::{ExtensionModel, ExtensionWindowId, ExtensionWindowSnapshot};
use super::read::WindowRead;
use super::resolve::WindowLookup;
use super::{
    FALLBACK_HOST_WINDOW_ID, LastFocusedExtensionWindow, VirtualExtensionWindow, VirtualPopupUrl,
    VirtualWindowHost, VirtualWindowOwner, VirtualWindowSnapshot, VirtualWindowTabsAccess,
    VirtualWindowUrls, WindowQueryOptions,
};

pub(super) struct ListPlugin;

impl Plugin for ListPlugin {
    fn build(&self, app: &mut App) {
        app.register_extension_method::<GetLastFocusedMethod>()
            .register_extension_method::<GetAllMethod>()
            .add_systems(
                Update,
                (
                    get_last_focused
                        .pipe(apply_responses)
                        .run_if(any_with_component::<GetLastFocusedMethod>),
                    get_all
                        .pipe(apply_responses)
                        .run_if(any_with_component::<GetAllMethod>),
                )
                    .in_set(ExtensionApiSet::Handle),
            );
    }
}

#[crate::method("windows.getLastFocused")]
#[derive(Component, Clone, Debug, Default, Deserialize)]
#[serde(transparent)]
struct GetLastFocusedMethod(WindowQueryOptions);

#[crate::method("windows.getAll")]
#[derive(Component, Clone, Debug, Default, Deserialize)]
#[serde(transparent)]
struct GetAllMethod(WindowQueryOptions);

fn get_last_focused(
    requests: Query<
        (Entity, &ExtensionRequest, &GetLastFocusedMethod),
        Added<GetLastFocusedMethod>,
    >,
    model: Single<&ExtensionModel>,
    last_focused: Single<&LastFocusedExtensionWindow>,
    mut reader: WindowRead,
) -> Vec<(Entity, Result<Value, crate::protocol::ExtensionApiError>)> {
    let mut outcomes = Vec::new();
    for (entity, pending, method) in &requests {
        let caller_id = pending.request.caller_context.extension_id();
        let own_focused = || {
            reader
                .lookup
                .windows
                .iter()
                .filter(|(_, _, snapshot, _, owner, ..)| {
                    snapshot.focused && owner.is_some_and(|owner| owner.0 == caller_id)
                })
                .map(|(_, wid, ..)| wid.0)
                .min()
        };
        let id = last_focused
            .0
            .filter(|id| reader.lookup.contains_id_for(*id, caller_id, &model))
            .or_else(own_focused)
            .or_else(|| WindowLookup::focused_host_id(&model))
            .or_else(|| model.windows.first().map(|window| window.id))
            .unwrap_or(FALLBACK_HOST_WINDOW_ID);
        let result = reader.value_by_id(
            id,
            Some(&method.0),
            &model,
            &pending.request,
            &pending.authorization,
        );
        outcomes.push((entity, result));
    }
    outcomes
}

fn get_all(
    requests: Query<(Entity, &ExtensionRequest, &GetAllMethod), Added<GetAllMethod>>,
    model: Single<&ExtensionModel>,
    windows: Query<
        (
            Entity,
            &ExtensionWindowId,
            &VirtualWindowSnapshot,
            Option<&VirtualWindowHost>,
            &VirtualWindowUrls,
            Option<&VirtualPopupUrl>,
            Option<&VirtualWindowOwner>,
        ),
        With<VirtualExtensionWindow>,
    >,
    mut tabs: VirtualWindowTabsAccess,
) -> Vec<(Entity, Result<Value, crate::protocol::ExtensionApiError>)> {
    let mut outcomes = Vec::new();
    for (entity, pending, method) in &requests {
        let options = &method.0;
        let caller_id = pending.request.caller_context.extension_id();
        let mut ordered: Vec<_> = windows
            .iter()
            .filter(|(_, _, _, _, _, _, owner)| owner.is_some_and(|owner| owner.0 == caller_id))
            .map(|(entity, wid, ..)| (wid.0, entity))
            .collect();
        ordered.sort_unstable_by_key(|(id, _)| *id);
        let mut claimed = HashSet::new();
        let mut focused_hosts = HashSet::new();
        let mut virtual_values = Vec::new();
        for (_, window_entity) in ordered {
            let Ok((_, wid, snapshot, host, urls, popup_url, _)) = windows.get(window_entity)
            else {
                continue;
            };
            tabs.refresh(
                window_entity,
                wid.0,
                &urls.0,
                popup_url.is_some(),
                &model,
                &mut claimed,
            );
            if snapshot.focused
                && let Some(host) = host
            {
                focused_hosts.insert(host.0);
            }
            let materialized = ExtensionWindowSnapshot::from((snapshot, wid.0));
            if options.matches_window(&materialized) {
                virtual_values.push(materialized.disclosed_value(
                    tabs.snapshots(window_entity, &model),
                    options.populate,
                    &pending.request,
                    &pending.authorization,
                ));
            }
        }
        let mut values = Vec::new();
        for window in &model.windows {
            if !options.matches_window(window) {
                continue;
            }
            let mut window = window.clone();
            if focused_hosts.contains(&window.id) {
                window.focused = true;
            }
            let mut window_tabs = Vec::new();
            for tab in &model.tabs {
                if tab.window_id == window.id && !claimed.contains(&tab.id) {
                    window_tabs.push(tab.clone());
                }
            }
            values.push(window.disclosed_value(
                window_tabs,
                options.populate,
                &pending.request,
                &pending.authorization,
            ));
        }
        values.extend(virtual_values);
        outcomes.push((entity, Ok(Value::Array(values))));
    }
    outcomes
}

fn apply_responses(
    In(outcomes): In<Vec<(Entity, Result<Value, crate::protocol::ExtensionApiError>)>>,
    mut commands: Commands,
) {
    for (entity, response) in outcomes {
        commands.entity(entity).insert(ExtensionResponse(response));
    }
}
