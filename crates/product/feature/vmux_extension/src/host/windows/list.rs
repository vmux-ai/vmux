use std::collections::HashSet;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use serde::Deserialize;
use serde_json::Value;

use super::super::method::{
    ExtensionApiSet, ExtensionCall, ExtensionMethodPlugin, ExtensionResponse,
};
use super::super::model::{
    DisclosedWindow, ExtensionModel, ExtensionWindowId, ExtensionWindowSnapshot,
};
use super::read::{ReadWindowResponse, RefreshedVirtualTabs};
use super::{
    FALLBACK_HOST_WINDOW_ID, LastFocusedExtensionWindow, VirtualExtensionWindow, VirtualPopupUrl,
    VirtualWindowHost, VirtualWindowOwner, VirtualWindowSnapshot, VirtualWindowTabs,
    VirtualWindowUrls, WindowQueryMatch, WindowQueryOptions,
};

pub(super) struct ListPlugin;

impl Plugin for ListPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ExtensionMethodPlugin::<GetLastFocusedMethod>::default(),
            ExtensionMethodPlugin::<GetAllMethod>::default(),
        ))
        .add_systems(
            Update,
            (
                get_last_focused.run_if(any_with_component::<GetLastFocusedMethod>),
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
    requests: Query<(Entity, &ExtensionCall, &GetLastFocusedMethod), Added<GetLastFocusedMethod>>,
    model: Single<&ExtensionModel>,
    last_focused: Single<&LastFocusedExtensionWindow>,
    windows: Query<
        (
            &ExtensionWindowId,
            &VirtualWindowSnapshot,
            Option<&VirtualWindowOwner>,
        ),
        With<VirtualExtensionWindow>,
    >,
    mut commands: Commands,
) {
    for (entity, pending, method) in &requests {
        let caller_id = pending.request.caller_context.extension_id();
        let own_focused = || {
            windows
                .iter()
                .filter(|(_, snapshot, owner)| {
                    snapshot.focused && owner.is_some_and(|owner| owner.0 == caller_id)
                })
                .map(|(wid, ..)| wid.0)
                .min()
        };
        let id = last_focused
            .0
            .filter(|id| {
                windows.iter().any(|(wid, _, owner)| {
                    wid.0 == *id && owner.is_some_and(|owner| owner.0 == caller_id)
                }) || model.windows.iter().any(|window| window.id == *id)
            })
            .or_else(own_focused)
            .or_else(|| model.windows.iter().find(|w| w.focused).map(|w| w.id))
            .or_else(|| model.windows.first().map(|window| window.id))
            .unwrap_or(FALLBACK_HOST_WINDOW_ID);
        commands.queue(ReadWindowResponse {
            entity,
            id,
            options: Some(method.0.clone()),
            request: pending.request.clone(),
            authorization: pending.authorization.clone(),
        });
    }
}

fn get_all(
    requests: Query<(Entity, &ExtensionCall, &GetAllMethod), Added<GetAllMethod>>,
    model: Single<&ExtensionModel>,
    mut windows: Query<
        (
            Entity,
            &ExtensionWindowId,
            &VirtualWindowSnapshot,
            &VirtualWindowUrls,
            Option<&VirtualWindowOwner>,
            Option<&VirtualWindowHost>,
            Option<&VirtualPopupUrl>,
            &mut VirtualWindowTabs,
        ),
        With<VirtualExtensionWindow>,
    >,
) -> Vec<(Entity, Result<Value, crate::protocol::ExtensionApiError>)> {
    let mut outcomes = Vec::new();
    for (entity, pending, method) in &requests {
        let options = &method.0;
        let caller_id = pending.request.caller_context.extension_id();
        let mut ordered: Vec<_> = windows
            .iter()
            .filter(|(_, _, _, _, owner, ..)| owner.is_some_and(|owner| owner.0 == caller_id))
            .map(|(entity, wid, ..)| (wid.0, entity))
            .collect();
        ordered.sort_unstable_by_key(|(id, _)| *id);
        let mut claimed = HashSet::new();
        let mut focused_hosts = HashSet::new();
        let mut virtual_values = Vec::new();
        for (_, window_entity) in ordered {
            let Ok((_, wid, snapshot, urls, _, host, popup_url, mut tabs)) =
                windows.get_mut(window_entity)
            else {
                continue;
            };
            let window_id = wid.0;
            let host_id = host.map(|host| host.0);
            let next_tabs = RefreshedVirtualTabs::from((
                &*tabs,
                window_id,
                urls.0.as_slice(),
                popup_url.is_some(),
                *model,
                &claimed,
            ))
            .0;
            claimed.extend(next_tabs.iter().copied());
            tabs.0 = next_tabs;
            if snapshot.focused
                && let Some(host) = host_id
            {
                focused_hosts.insert(host);
            }
            let materialized = ExtensionWindowSnapshot::from((snapshot, window_id));
            if bool::from(WindowQueryMatch(options, &materialized)) {
                let tab_snapshots = tabs
                    .0
                    .iter()
                    .filter_map(|id| model.tabs.iter().find(|t| t.id == *id).cloned())
                    .collect();
                virtual_values.push(Value::from(DisclosedWindow {
                    window: &materialized,
                    tabs: tab_snapshots,
                    populate: options.populate,
                    request: &pending.request,
                    authorization: &pending.authorization,
                }));
            }
        }
        let mut values = Vec::new();
        for window in &model.windows {
            if !bool::from(WindowQueryMatch(options, window)) {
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
            values.push(Value::from(DisclosedWindow {
                window: &window,
                tabs: window_tabs,
                populate: options.populate,
                request: &pending.request,
                authorization: &pending.authorization,
            }));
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
