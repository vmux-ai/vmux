use std::collections::HashSet;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use serde::Deserialize;
use serde_json::Value;

use crate::protocol::ExtensionApiError;

use super::super::method::{
    ExtensionApiSet, ExtensionCall, ExtensionMethodPlugin, ExtensionResponse,
};
use super::super::model::{ExtensionModel, ExtensionModelEvent, VirtualWindowModelEvent};
use super::read::WindowRead;
use super::{CloseExtensionWindowRequest, LastFocusedExtensionWindow, WINDOW_ID_NONE};

pub(super) struct RemovePlugin;

impl Plugin for RemovePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(ExtensionMethodPlugin::<RemoveMethod>::default())
            .add_systems(
                Update,
                remove
                    .in_set(ExtensionApiSet::Handle)
                    .run_if(any_with_component::<RemoveMethod>),
            );
    }
}

#[crate::method("windows.remove", positional)]
#[derive(Component, Clone, Debug, Deserialize)]
struct RemoveMethod {
    window_id: i32,
}

fn remove(
    requests: Query<(Entity, &ExtensionCall, &RemoveMethod), Added<RemoveMethod>>,
    model: Single<&ExtensionModel>,
    mut last_focused: Single<&mut LastFocusedExtensionWindow>,
    mut windows: WindowRead,
    mut close_window: MessageWriter<CloseExtensionWindowRequest>,
    mut virtual_events: MessageWriter<VirtualWindowModelEvent>,
    mut commands: Commands,
) {
    let mut removed = HashSet::new();
    for (entity, pending, method) in &requests {
        let id = match windows.resolve_id(method.window_id, &pending.request.caller_context, &model)
        {
            Ok(id) => id,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(ExtensionResponse(Err(error)));
                continue;
            }
        };
        let mut claimed: HashSet<i32> = windows
            .tabs
            .iter()
            .filter(|(window_entity, wid, _)| wid.0 != id && !removed.contains(window_entity))
            .flat_map(|(_, _, tabs)| tabs.0.iter().copied())
            .collect();
        let caller_id = pending.request.caller_context.extension_id();
        let Some((target, _, snapshot, urls, _, host, popup_url)) =
            windows
                .windows
                .iter()
                .find(|(window_entity, wid, _, _, owner, ..)| {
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
        let has_popup = popup_url.is_some();
        let urls = urls.0.clone();
        let focused = snapshot.focused;
        let host_window_id = host.map(|host| host.0);
        if !windows.refresh_tabs(target, id, &urls, has_popup, &model, &mut claimed) {
            continue;
        }
        let tab_ids = windows
            .tabs
            .get(target)
            .map_or_else(|_| Vec::new(), |(_, _, tabs)| tabs.0.clone());
        let caller_prefix = format!("chrome-extension://{caller_id}/");
        let remaining_urls = urls
            .iter()
            .skip(usize::from(has_popup))
            .filter(|url| url.starts_with(&caller_prefix))
            .cloned()
            .collect();
        removed.insert(target);
        commands.entity(target).despawn();
        virtual_events.write(VirtualWindowModelEvent {
            owner: caller_id.to_string(),
            event: ExtensionModelEvent::WindowRemoved { window_id: id },
        });
        if focused {
            let fallback = host_window_id
                .filter(|id| model.windows.iter().any(|w| w.id == *id))
                .or_else(|| model.windows.iter().find(|w| w.focused).map(|w| w.id))
                .or_else(|| model.windows.first().map(|w| w.id))
                .unwrap_or(WINDOW_ID_NONE);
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
