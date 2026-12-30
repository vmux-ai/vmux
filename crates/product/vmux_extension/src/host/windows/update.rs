use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use serde::Deserialize;

use crate::protocol::ExtensionApiError;

use super::super::method::{
    ExtensionApiSet, ExtensionCall, ExtensionMethodPlugin, ExtensionResponse,
};
use super::super::model::{
    DisclosedWindow, ExtensionModel, ExtensionModelEvent, ExtensionWindowId,
    ExtensionWindowSnapshot, VirtualWindowModelEvent, WindowEventsDiff,
};
use super::read::ResolvedWindowId;
use super::{
    ApplyVirtualWindowPatch, ApplyWindowPatch, LastFocusedExtensionWindow, UpdateHostWindowRequest,
    VirtualExtensionWindow, VirtualWindowOwner, VirtualWindowSnapshot, VirtualWindowTabs,
    VirtualWindowUrls, WINDOW_ID_NONE, WindowUpdateInfo, WindowUpdatePatch,
};

pub(super) struct UpdatePlugin;

impl Plugin for UpdatePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(ExtensionMethodPlugin::<UpdateMethod>::default())
            .add_systems(
                Update,
                update
                    .pipe(apply_responses)
                    .in_set(ExtensionApiSet::Handle)
                    .run_if(any_with_component::<UpdateMethod>),
            );
    }
}

#[crate::method("windows.update", positional)]
#[derive(Component, Clone, Debug, Deserialize)]
struct UpdateMethod {
    window_id: i32,
    update_info: WindowUpdateInfo,
}

impl TryFrom<(i32, &WindowUpdateInfo)> for UpdateHostWindowRequest {
    type Error = ExtensionApiError;

    fn try_from((id, info): (i32, &WindowUpdateInfo)) -> Result<Self, Self::Error> {
        let patch = Self {
            window_id: id,
            left: info.left,
            top: info.top,
            width: info.width,
            height: info.height,
            focused: info.focused,
            draw_attention: info.draw_attention,
            state: info.state.clone(),
        };
        <()>::try_from(WindowUpdatePatch(&patch))?;
        Ok(patch)
    }
}

struct VirtualUpdateOutcome<'a> {
    owner: &'a str,
    result: serde_json::Value,
    events: Vec<ExtensionModelEvent>,
    fallback_focus: Option<i32>,
}

impl<'a>
    From<(
        &'a UpdateHostWindowRequest,
        i32,
        &mut VirtualWindowSnapshot,
        &'a VirtualWindowTabs,
        &'a ExtensionModel,
        &'a ExtensionCall,
    )> for VirtualUpdateOutcome<'a>
{
    fn from(
        (patch, id, snapshot, tabs, model, pending): (
            &'a UpdateHostWindowRequest,
            i32,
            &mut VirtualWindowSnapshot,
            &'a VirtualWindowTabs,
            &'a ExtensionModel,
            &'a ExtensionCall,
        ),
    ) -> Self {
        let before = ExtensionWindowSnapshot::from((&*snapshot, id));
        let was_focused = before.focused;
        let () = From::from(ApplyVirtualWindowPatch(patch, snapshot));
        let mut after = ExtensionWindowSnapshot::from((&*snapshot, id));
        let mut events = Vec::from(WindowEventsDiff {
            before: &before,
            after: &after,
            none_id: WINDOW_ID_NONE,
        });
        let mut fallback_focus = None;
        if patch.focused == Some(false) && was_focused {
            snapshot.focused = false;
            after.focused = false;
            let fallback = model
                .windows
                .iter()
                .find(|w| w.focused)
                .map_or(WINDOW_ID_NONE, |w| w.id);
            fallback_focus = Some(fallback);
            events.retain(|event| !matches!(event, ExtensionModelEvent::WindowFocusChanged { .. }));
            events.push(ExtensionModelEvent::WindowFocusChanged {
                window_id: fallback,
            });
        }
        let tab_snapshots = tabs
            .0
            .iter()
            .filter_map(|tab_id| model.tabs.iter().find(|tab| tab.id == *tab_id).cloned())
            .collect();
        let result = serde_json::Value::from(DisclosedWindow {
            window: &after,
            tabs: tab_snapshots,
            populate: true,
            request: &pending.request,
            authorization: &pending.authorization,
        });
        Self {
            owner: pending.request.caller_context.as_ref(),
            result,
            events,
            fallback_focus,
        }
    }
}

struct HostUpdateOutcome<'a> {
    _request: &'a ExtensionCall,
    value: serde_json::Value,
    events: Vec<ExtensionModelEvent>,
}

impl<'a> TryFrom<(&UpdateHostWindowRequest, &ExtensionModel, &'a ExtensionCall)>
    for HostUpdateOutcome<'a>
{
    type Error = ExtensionApiError;

    fn try_from(
        (patch, model, pending): (&UpdateHostWindowRequest, &ExtensionModel, &'a ExtensionCall),
    ) -> Result<Self, Self::Error> {
        let id = patch.window_id;
        let before = model
            .windows
            .iter()
            .find(|window| window.id == id)
            .cloned()
            .ok_or_else(|| {
                ExtensionApiError::from(("window_not_found", "window is unavailable"))
            })?;
        let mut after = before.clone();
        let () = From::from(ApplyWindowPatch(patch, &mut after));
        let events = Vec::from(WindowEventsDiff {
            before: &before,
            after: &after,
            none_id: WINDOW_ID_NONE,
        });
        let tabs = model
            .tabs
            .iter()
            .filter(|tab| tab.window_id == id)
            .cloned()
            .collect();
        let value = serde_json::Value::from(DisclosedWindow {
            window: &after,
            tabs,
            populate: true,
            request: &pending.request,
            authorization: &pending.authorization,
        });
        Ok(Self {
            _request: pending,
            value,
            events,
        })
    }
}

fn update(
    requests: Query<(Entity, &ExtensionCall, &UpdateMethod), Added<UpdateMethod>>,
    model: Single<&ExtensionModel>,
    mut last_focused: Single<&mut LastFocusedExtensionWindow>,
    mut windows: Query<
        (
            Entity,
            &ExtensionWindowId,
            &mut VirtualWindowSnapshot,
            &VirtualWindowUrls,
            &VirtualWindowTabs,
            Option<&VirtualWindowOwner>,
        ),
        With<VirtualExtensionWindow>,
    >,
    mut update_host_window: MessageWriter<UpdateHostWindowRequest>,
    mut events: MessageWriter<ExtensionModelEvent>,
    mut virtual_events: MessageWriter<VirtualWindowModelEvent>,
) -> Vec<(Entity, Result<serde_json::Value, ExtensionApiError>)> {
    let mut outcomes = Vec::new();
    for (entity, pending, method) in &requests {
        let resolved_id = {
            let entries: Vec<_> = windows
                .iter()
                .map(|(_, wid, snap, urls, _, owner)| {
                    (
                        wid.0,
                        snap.focused,
                        urls.0.as_slice(),
                        owner.map(|o| o.0.as_str()),
                    )
                })
                .collect();
            ResolvedWindowId::try_from((
                method.window_id,
                entries.as_slice(),
                &pending.request.caller_context,
                *model,
            ))
            .map(|r| r.0)
        };
        let patch =
            resolved_id.and_then(|id| UpdateHostWindowRequest::try_from((id, &method.update_info)));
        let patch = match patch {
            Ok(patch) => patch,
            Err(error) => {
                outcomes.push((entity, Err(error)));
                continue;
            }
        };
        let id = patch.window_id;
        let caller_id = pending.request.caller_context.as_ref();
        let target = windows
            .iter()
            .find_map(|(window_entity, wid, _, _, _, owner)| {
                (wid.0 == id).then_some((
                    window_entity,
                    owner.is_some_and(|owner| owner.0 == caller_id),
                ))
            });
        if let Some((target_entity, owned)) = target {
            if !owned {
                outcomes.push((
                    entity,
                    Err(ExtensionApiError::from((
                        "window_not_found",
                        "window is unavailable",
                    ))),
                ));
                continue;
            }
            if patch.focused == Some(true) {
                for (_, wid, mut entry, ..) in &mut windows {
                    if wid.0 != id {
                        entry.focused = false;
                    }
                }
                last_focused.0 = Some(id);
            }
            let (_, _, mut snapshot, _, tabs, _) =
                windows.get_mut(target_entity).expect("known window");
            let outcome =
                VirtualUpdateOutcome::from((&patch, id, &mut *snapshot, tabs, *model, pending));
            if let Some(fallback) = outcome.fallback_focus {
                last_focused.0 = (fallback >= 0).then_some(fallback);
            }
            for event in outcome.events {
                virtual_events.write(VirtualWindowModelEvent {
                    owner: outcome.owner.to_string(),
                    event,
                });
            }
            outcomes.push((entity, Ok(outcome.result)));
            continue;
        }
        let response = match HostUpdateOutcome::try_from((&patch, *model, pending)) {
            Ok(outcome) => {
                if patch.focused == Some(true) {
                    last_focused.0 = Some(id);
                }
                for event in outcome.events {
                    events.write(event);
                }
                update_host_window.write(patch);
                Ok(outcome.value)
            }
            Err(error) => Err(error),
        };
        outcomes.push((entity, response));
    }
    outcomes
}

fn apply_responses(
    In(outcomes): In<Vec<(Entity, Result<serde_json::Value, ExtensionApiError>)>>,
    mut commands: Commands,
) {
    for (entity, response) in outcomes {
        commands.entity(entity).insert(ExtensionResponse(response));
    }
}
