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
    VirtualWindowHost, VirtualWindowOwner, VirtualWindowSnapshot, VirtualWindowTabSync,
    VirtualWindowTabView, VirtualWindowTabs, VirtualWindowUrls, VirtualWindowView,
    WindowQueryOptions,
};

pub(super) struct ListPlugin;

impl Plugin for ListPlugin {
    fn build(&self, app: &mut App) {
        app.register_extension_method::<GetLastFocusedMethod>()
            .register_extension_method::<GetAllMethod>()
            .add_systems(
                Update,
                (get_last_focused, get_all).in_set(ExtensionApiSet::Handle),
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
    mut commands: Commands,
) {
    for (entity, pending, method) in &requests {
        let caller_id = pending.request.caller_context.extension_id();
        let own_focused = || {
            reader
                .lookup
                .windows
                .iter()
                .filter(|(_, _, snapshot, _, owner)| {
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
        commands.entity(entity).insert(ExtensionResponse(result));
    }
}

fn get_all(
    requests: Query<(Entity, &ExtensionRequest, &GetAllMethod), Added<GetAllMethod>>,
    model: Single<&ExtensionModel>,
    mut windows: Query<
        (
            Entity,
            &ExtensionWindowId,
            &VirtualWindowSnapshot,
            Option<&VirtualWindowHost>,
            &VirtualWindowUrls,
            Option<&VirtualPopupUrl>,
            &mut VirtualWindowTabs,
            Option<&VirtualWindowOwner>,
        ),
        With<VirtualExtensionWindow>,
    >,
    mut commands: Commands,
) {
    for (entity, pending, method) in &requests {
        let options = &method.0;
        let caller_id = pending.request.caller_context.extension_id();
        let mut ordered: Vec<_> = windows
            .iter()
            .filter(|(_, _, _, _, _, _, _, owner)| owner.is_some_and(|owner| owner.0 == caller_id))
            .map(|(entity, wid, ..)| (wid.0, entity))
            .collect();
        ordered.sort_unstable_by_key(|(id, _)| *id);
        let mut claimed = HashSet::new();
        let mut focused_hosts = HashSet::new();
        let mut virtual_values = Vec::new();
        for (_, window_entity) in ordered {
            let Ok((_, wid, snapshot, host, urls, popup_url, mut tabs, _)) =
                windows.get_mut(window_entity)
            else {
                continue;
            };
            VirtualWindowTabSync(&mut tabs).refresh(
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
            let materialized = ExtensionWindowSnapshot::from((VirtualWindowView(snapshot), wid.0));
            if VirtualWindowView::matches_type(&materialized, Some(options)) {
                virtual_values.push(VirtualWindowView::disclosed_value(
                    &materialized,
                    VirtualWindowTabView(&tabs).snapshots(&model),
                    options.populate,
                    &pending.request,
                    &pending.authorization,
                ));
            }
        }
        let mut values = Vec::new();
        for window in &model.windows {
            if !VirtualWindowView::matches_type(window, Some(options)) {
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
                options.populate,
                &pending.request,
                &pending.authorization,
            ));
        }
        values.extend(virtual_values);
        commands
            .entity(entity)
            .insert(ExtensionResponse(Ok(Value::Array(values))));
    }
}
