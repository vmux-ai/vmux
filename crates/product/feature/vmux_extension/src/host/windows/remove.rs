use std::collections::HashSet;

use bevy::prelude::*;
use serde::Deserialize;
use serde_json::Value;

use crate::protocol::ExtensionApiError;

use super::super::method::{
    ExtensionApiSet, ExtensionMethodAppExt, ExtensionRequest, ExtensionResponse,
};
use super::super::model::{
    ExtensionModel, ExtensionModelEvent, ExtensionWindowId, VirtualWindowModelEvent,
};
use super::resolve::WindowLookup;
use super::{
    CloseExtensionWindowRequest, LastFocusedExtensionWindow, VirtualExtensionWindow,
    VirtualPopupUrl, VirtualWindowHost, VirtualWindowTabSync, VirtualWindowTabs,
};

pub(super) struct RemovePlugin;

impl Plugin for RemovePlugin {
    fn build(&self, app: &mut App) {
        app.register_extension_method::<RemoveMethod>()
            .add_systems(Update, remove.in_set(ExtensionApiSet::Handle));
    }
}

#[crate::method("windows.remove", positional)]
#[derive(Component, Clone, Debug, Deserialize)]
struct RemoveMethod {
    window_id: i32,
}

#[allow(clippy::too_many_arguments)]
fn remove(
    requests: Query<(Entity, &ExtensionRequest, &RemoveMethod), Added<RemoveMethod>>,
    model: Single<&ExtensionModel>,
    mut last_focused: Single<&mut LastFocusedExtensionWindow>,
    lookup: WindowLookup,
    mut window_tabs: Query<
        (
            Entity,
            &ExtensionWindowId,
            Option<&VirtualWindowHost>,
            Option<&VirtualPopupUrl>,
            &mut VirtualWindowTabs,
        ),
        With<VirtualExtensionWindow>,
    >,
    mut close_window: MessageWriter<CloseExtensionWindowRequest>,
    mut virtual_events: MessageWriter<VirtualWindowModelEvent>,
    mut commands: Commands,
) {
    let mut removed = HashSet::new();
    for (entity, pending, method) in &requests {
        let id = match lookup.resolve_id(method.window_id, &pending.request.caller_context, &model)
        {
            Ok(id) => id,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(ExtensionResponse(Err(error)));
                continue;
            }
        };
        let mut claimed: HashSet<i32> = window_tabs
            .iter()
            .filter(|(window_entity, wid, ..)| wid.0 != id && !removed.contains(window_entity))
            .flat_map(|(_, _, _, _, tabs)| tabs.0.iter().copied())
            .collect();
        let caller_id = pending.request.caller_context.extension_id();
        let Some((target, _, snapshot, urls, _)) =
            lookup
                .windows
                .iter()
                .find(|(window_entity, wid, _, _, owner)| {
                    wid.0 == id
                        && !removed.contains(window_entity)
                        && owner.is_some_and(|owner| owner.0 == caller_id)
                })
        else {
            commands
                .entity(entity)
                .insert(ExtensionResponse(Err(ExtensionApiError::new(
                    "window_not_found",
                    "extension window is unavailable",
                ))));
            continue;
        };
        let Ok((_, _, host, popup_url, mut tabs)) = window_tabs.get_mut(target) else {
            continue;
        };
        let has_popup = popup_url.is_some();
        VirtualWindowTabSync(&mut tabs).refresh(id, &urls.0, has_popup, &model, &mut claimed);
        let tab_ids = tabs.0.clone();
        let caller_prefix = format!("chrome-extension://{caller_id}/");
        let remaining_urls = urls
            .0
            .iter()
            .skip(usize::from(has_popup))
            .filter(|url| url.starts_with(&caller_prefix))
            .cloned()
            .collect();
        let focused = snapshot.focused;
        let host_window_id = host.map(|host| host.0);
        removed.insert(target);
        commands.entity(target).despawn();
        virtual_events.write(VirtualWindowModelEvent {
            owner: caller_id.to_string(),
            event: ExtensionModelEvent::WindowRemoved { window_id: id },
        });
        if focused {
            let fallback = WindowLookup::focus_fallback(host_window_id, &model);
            last_focused.0 = (fallback >= 0).then_some(fallback);
            virtual_events.write(VirtualWindowModelEvent {
                owner: caller_id.to_string(),
                event: ExtensionModelEvent::WindowFocusChanged {
                    window_id: fallback,
                },
            });
        }
        close_window.write(CloseExtensionWindowRequest {
            window_id: Some(id),
            tab_ids,
            urls: remaining_urls,
        });
        commands
            .entity(entity)
            .insert(ExtensionResponse(Ok(Value::Null)));
    }
}
