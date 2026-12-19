use bevy::prelude::*;
use serde::Deserialize;

use crate::protocol::ExtensionApiError;

use super::super::method::{ExtensionApiSet, ExtensionRequest, ExtensionResponse};
use super::super::model::{
    ExtensionModel, ExtensionModelEvent, ExtensionWindowId, ExtensionWindowSnapshot,
    VirtualWindowModelEvent,
};
use super::resolve::WindowLookup;
use super::{
    LastFocusedExtensionWindow, UpdateHostWindowRequest, VirtualExtensionWindow,
    VirtualWindowOwner, VirtualWindowSnapshot, VirtualWindowTabView, VirtualWindowTabs,
    VirtualWindowView, WINDOW_ID_NONE, WindowUpdateInfo, WindowUpdatePatch,
};

pub(super) struct UpdatePlugin;

impl Plugin for UpdatePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, update.in_set(ExtensionApiSet::Handle));
    }
}

#[crate::method("windows.update", positional)]
#[derive(Component, Clone, Debug, Deserialize)]
struct UpdateMethod {
    window_id: i32,
    update_info: WindowUpdateInfo,
}

struct WindowUpdateOutcome<'a>(&'a UpdateHostWindowRequest);

impl WindowUpdateOutcome<'_> {
    fn build(
        id: i32,
        info: &WindowUpdateInfo,
    ) -> Result<UpdateHostWindowRequest, ExtensionApiError> {
        let patch = UpdateHostWindowRequest {
            window_id: id,
            left: info.left,
            top: info.top,
            width: info.width,
            height: info.height,
            focused: info.focused,
            draw_attention: info.draw_attention,
            state: info.state.clone(),
        };
        WindowUpdatePatch(&patch).validate()?;
        Ok(patch)
    }

    fn apply_virtual(
        &self,
        id: i32,
        snapshot: &mut VirtualWindowSnapshot,
        model: &ExtensionModel,
    ) -> (
        ExtensionWindowSnapshot,
        Vec<ExtensionModelEvent>,
        Option<i32>,
    ) {
        let before = VirtualWindowView(snapshot).to_snapshot(id);
        let was_focused = before.focused;
        WindowUpdatePatch(self.0).apply_to_virtual(snapshot);
        let mut after = VirtualWindowView(snapshot).to_snapshot(id);
        let mut events = VirtualWindowView::events_since(&before, &after);
        let mut fallback_focus = None;
        if self.0.focused == Some(false) && was_focused {
            snapshot.focused = false;
            after.focused = false;
            let fallback = WindowLookup::focused_host_id(model).unwrap_or(WINDOW_ID_NONE);
            fallback_focus = Some(fallback);
            events.retain(|event| !matches!(event, ExtensionModelEvent::WindowFocusChanged { .. }));
            events.push(ExtensionModelEvent::WindowFocusChanged {
                window_id: fallback,
            });
        }
        (after, events, fallback_focus)
    }

    fn apply_host(
        &self,
        id: i32,
        model: &ExtensionModel,
        pending: &ExtensionRequest,
    ) -> Result<(serde_json::Value, Vec<ExtensionModelEvent>), ExtensionApiError> {
        let before = model
            .windows
            .iter()
            .find(|window| window.id == id)
            .cloned()
            .ok_or_else(|| ExtensionApiError::new("window_not_found", "window is unavailable"))?;
        let mut after = before.clone();
        WindowUpdatePatch(self.0).apply_to(&mut after);
        let events = VirtualWindowView::events_since(&before, &after);
        let tabs = model
            .tabs
            .iter()
            .filter(|tab| tab.window_id == id)
            .cloned()
            .collect();
        let value = VirtualWindowView::disclosed_value(
            &after,
            tabs,
            true,
            &pending.request,
            &pending.authorization,
        );
        Ok((value, events))
    }
}

#[allow(clippy::too_many_arguments)]
fn update(
    requests: Query<(Entity, &ExtensionRequest, &UpdateMethod), Added<UpdateMethod>>,
    model: Single<&ExtensionModel>,
    mut last_focused: Single<&mut LastFocusedExtensionWindow>,
    mut windows: ParamSet<(
        WindowLookup,
        Query<
            (
                Entity,
                &ExtensionWindowId,
                &mut VirtualWindowSnapshot,
                &VirtualWindowTabs,
                Option<&VirtualWindowOwner>,
            ),
            With<VirtualExtensionWindow>,
        >,
    )>,
    mut update_host_window: MessageWriter<UpdateHostWindowRequest>,
    mut events: MessageWriter<ExtensionModelEvent>,
    mut virtual_events: MessageWriter<VirtualWindowModelEvent>,
    mut commands: Commands,
) {
    for (entity, pending, method) in &requests {
        let patch = windows
            .p0()
            .resolve_id(method.window_id, &pending.request.caller_context, &model)
            .and_then(|id| WindowUpdateOutcome::build(id, &method.update_info));
        let patch = match patch {
            Ok(patch) => patch,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(ExtensionResponse(Err(error)));
                continue;
            }
        };
        let id = patch.window_id;
        let caller_id = pending.request.caller_context.extension_id();
        let target = windows
            .p1()
            .iter()
            .find_map(|(window_entity, wid, _, _, owner)| {
                (wid.0 == id).then_some((
                    window_entity,
                    owner.is_some_and(|owner| owner.0 == caller_id),
                ))
            });
        if let Some((target_entity, owned)) = target {
            if !owned {
                commands
                    .entity(entity)
                    .insert(ExtensionResponse(Err(ExtensionApiError::new(
                        "window_not_found",
                        "window is unavailable",
                    ))));
                continue;
            }
            if patch.focused == Some(true) {
                for (_, wid, mut entry, ..) in &mut windows.p1() {
                    if wid.0 != id {
                        entry.focused = false;
                    }
                }
                last_focused.0 = Some(id);
            }
            let mut virtual_windows = windows.p1();
            let (_, _, mut snapshot, tabs, _) = virtual_windows
                .get_mut(target_entity)
                .expect("known window");
            let (after, emitted, fallback) =
                WindowUpdateOutcome(&patch).apply_virtual(id, &mut snapshot, &model);
            if let Some(fallback) = fallback {
                last_focused.0 = (fallback >= 0).then_some(fallback);
            }
            let result = VirtualWindowView::disclosed_value(
                &after,
                VirtualWindowTabView(tabs).snapshots(&model),
                true,
                &pending.request,
                &pending.authorization,
            );
            for event in emitted {
                virtual_events.write(VirtualWindowModelEvent {
                    owner: caller_id.to_string(),
                    event,
                });
            }
            commands
                .entity(entity)
                .insert(ExtensionResponse(Ok(result)));
            continue;
        }
        let response = match WindowUpdateOutcome(&patch).apply_host(id, &model, pending) {
            Ok((value, emitted)) => {
                if patch.focused == Some(true) {
                    last_focused.0 = Some(id);
                }
                for event in emitted {
                    events.write(event);
                }
                update_host_window.write(patch);
                Ok(value)
            }
            Err(error) => Err(error),
        };
        commands.entity(entity).insert(ExtensionResponse(response));
    }
}
