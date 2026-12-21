use std::collections::HashSet;

use bevy::prelude::*;
use serde::Deserialize;
use serde_json::Value;

use crate::protocol::ExtensionApiError;

use super::super::method::{
    ExtensionApiSet, ExtensionMethodAppExt, ExtensionRequest, ExtensionResponse,
};
use super::super::model::{ExtensionModel, ExtensionModelEvent, VirtualWindowModelEvent};
use super::resolve::WindowLookup;
use super::{
    CloseExtensionWindowRequest, LastFocusedExtensionWindow, VirtualExtensionWindow,
    VirtualPopupUrl, VirtualWindowHost, VirtualWindowTabsAccess,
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
    window_meta: Query<
        (Option<&VirtualWindowHost>, Option<&VirtualPopupUrl>),
        With<VirtualExtensionWindow>,
    >,
    mut window_tabs: VirtualWindowTabsAccess,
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
        let mut claimed = window_tabs.claimed_except(id, &removed);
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
        let Ok((host, popup_url)) = window_meta.get(target) else {
            continue;
        };
        let has_popup = popup_url.is_some();
        if !window_tabs.refresh(target, id, &urls.0, has_popup, &model, &mut claimed) {
            continue;
        }
        let tab_ids = window_tabs.tab_ids(target);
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
