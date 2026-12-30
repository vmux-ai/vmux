use std::collections::HashSet;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use serde::Deserialize;
use serde_json::Value;

use crate::protocol::ExtensionApiError;

use super::super::method::{
    ExtensionApiSet, ExtensionCall, ExtensionMethodPlugin, ExtensionResponse,
};
use super::super::model::{
    ExtensionModel, ExtensionModelEvent, ExtensionWindowId, VirtualWindowModelEvent,
};
use super::read::{RefreshedVirtualTabs, ResolvedWindowId};
use super::{
    CloseExtensionWindowRequest, LastFocusedExtensionWindow, VirtualExtensionWindow,
    VirtualPopupUrl, VirtualWindowHost, VirtualWindowOwner, VirtualWindowSnapshot,
    VirtualWindowTabs, VirtualWindowUrls, WINDOW_ID_NONE,
};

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
    mut close_window: MessageWriter<CloseExtensionWindowRequest>,
    mut virtual_events: MessageWriter<VirtualWindowModelEvent>,
    mut commands: Commands,
) {
    let mut removed = HashSet::new();
    for (entity, pending, method) in &requests {
        let entries: Vec<_> = windows
            .iter()
            .map(|(_, wid, s, u, o, ..)| {
                (wid.0, s.focused, u.0.as_slice(), o.map(|o| o.0.as_str()))
            })
            .collect();
        let resolved = ResolvedWindowId::try_from((
            method.window_id,
            entries.as_slice(),
            &pending.request.caller_context,
            *model,
        ));
        let id = match resolved {
            Ok(resolved) => resolved.0,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(ExtensionResponse(Err(error)));
                continue;
            }
        };
        let claimed: HashSet<i32> = windows
            .iter()
            .filter(|(we, wid, ..)| wid.0 != id && !removed.contains(we))
            .flat_map(|(.., tabs)| tabs.0.iter().copied())
            .collect();
        let caller_id = pending.request.caller_context.as_ref();
        let target = windows.iter().find_map(|(we, wid, _, _, owner, ..)| {
            (wid.0 == id && !removed.contains(&we) && owner.is_some_and(|o| o.0 == caller_id))
                .then_some(we)
        });
        let Some(target) = target else {
            let err =
                ExtensionApiError::from(("window_not_found", "extension window is unavailable"));
            commands.entity(entity).insert(ExtensionResponse(Err(err)));
            continue;
        };
        let Ok((_, _, snap, urls, _, host, popup_url, mut tabs)) = windows.get_mut(target) else {
            continue;
        };
        let (has_popup, focused, host_id) = (popup_url.is_some(), snap.focused, host.map(|h| h.0));
        tabs.0 = RefreshedVirtualTabs::from((
            &*tabs,
            id,
            urls.0.as_slice(),
            has_popup,
            *model,
            &claimed,
        ))
        .0;
        let tab_ids = tabs.0.clone();
        let prefix = format!("chrome-extension://{caller_id}/");
        let remaining_urls = urls
            .0
            .iter()
            .skip(usize::from(has_popup))
            .filter(|url| url.starts_with(&prefix))
            .cloned()
            .collect();
        removed.insert(target);
        commands.entity(target).despawn();
        virtual_events.write(VirtualWindowModelEvent {
            owner: caller_id.to_string(),
            event: ExtensionModelEvent::WindowRemoved { window_id: id },
        });
        if focused {
            let fallback = host_id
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
