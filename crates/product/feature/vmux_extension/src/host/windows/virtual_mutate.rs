use bevy_ecs::prelude::*;
use serde_json::Value;

use crate::protocol::ApiRequest;

use super::super::bridge::BridgeAuthorization;
use super::super::model::{ExtensionModel, ExtensionModelEvent};
use super::{
    UpdateHostWindowRequest, VirtualWindowTabView, VirtualWindowView, VirtualWindows,
    WINDOW_ID_NONE, WindowUpdatePatch,
};

impl VirtualWindows<'_, '_> {
    pub(super) fn update_virtual(
        &mut self,
        target: Entity,
        id: i32,
        update: &UpdateHostWindowRequest,
        model: &ExtensionModel,
        request: &ApiRequest,
        authorization: &BridgeAuthorization,
    ) -> Value {
        let before = VirtualWindowView(self.windows.get(target).expect("known extension window").2)
            .to_snapshot(id);
        let was_focused = before.focused;
        if update.focused == Some(true) {
            for (_, wid, mut entry, ..) in &mut self.windows {
                entry.focused = wid.0 == id;
            }
            self.last_focused.0 = Some(id);
        }
        let (_, _, mut snapshot, _, _, _, tabs) = self
            .windows
            .get_mut(target)
            .expect("known extension window");
        WindowUpdatePatch(update).apply_to_virtual(&mut snapshot);
        let mut after = VirtualWindowView(&snapshot).to_snapshot(id);
        let mut events = VirtualWindowView::events_since(&before, &after);
        if update.focused == Some(false) && was_focused {
            snapshot.focused = false;
            after.focused = false;
            let fallback = Self::focused_host_id(model).unwrap_or(WINDOW_ID_NONE);
            self.last_focused.0 = (fallback >= 0).then_some(fallback);
            events.retain(|event| !matches!(event, ExtensionModelEvent::WindowFocusChanged { .. }));
            events.push(ExtensionModelEvent::WindowFocusChanged {
                window_id: fallback,
            });
        }
        let result = VirtualWindowView::disclosed_value(
            &after,
            VirtualWindowTabView(&tabs).snapshots(model),
            true,
            request,
            authorization,
        );
        let caller_id = request.caller_context.extension_id();
        for event in events {
            self.emit_virtual_event(caller_id, event);
        }
        result
    }
}
