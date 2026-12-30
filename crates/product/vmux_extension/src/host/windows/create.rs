use std::collections::HashMap;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::platform::SUPPORTS_NATIVE_POPUPS;

use super::super::manager_page::popup;
use super::super::method::{
    ExtensionApiSet, ExtensionCall, ExtensionMethodPlugin, ExtensionResponse,
};
use super::super::model::{
    DisclosedWindow, ExtensionModel, ExtensionModelEvent, ExtensionWindowId,
    VirtualWindowModelEvent,
};
use super::create_spec::CreateWindowPlan;
use super::{
    ExtensionWindowSequence, FIRST_VIRTUAL_WINDOW_ID, LastFocusedExtensionWindow,
    OpenExtensionWindowRequest, VirtualExtensionWindow, VirtualPopupUrl, VirtualWindowHost,
    VirtualWindowOwner, VirtualWindowSnapshot, VirtualWindowTabs, VirtualWindowUrls,
};

pub(super) struct CreatePlugin;

impl Plugin for CreatePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(ExtensionMethodPlugin::<CreateMethod>::default())
            .add_systems(
                Update,
                create
                    .in_set(ExtensionApiSet::Handle)
                    .run_if(any_with_component::<CreateMethod>),
            );
    }
}

#[crate::method("windows.create")]
#[derive(Component, Clone, Debug, Default)]
pub(super) struct CreateMethod {
    pub(super) url: Option<Value>,
    pub(super) focused: Option<bool>,
    pub(super) window_type: Option<String>,
    pub(super) state: Option<String>,
    pub(super) incognito: Option<bool>,
    pub(super) has_tab_id: bool,
    pub(super) has_bounds: bool,
    pub(super) left: Option<i64>,
    pub(super) top: Option<i64>,
    pub(super) width: Option<i64>,
    pub(super) height: Option<i64>,
}

impl<'de> Deserialize<'de> for CreateMethod {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let map = Map::<String, Value>::deserialize(deserializer)?;
        Ok(Self {
            url: map.get("url").cloned(),
            focused: map.get("focused").and_then(Value::as_bool),
            window_type: map.get("type").and_then(Value::as_str).map(str::to_string),
            state: map.get("state").and_then(Value::as_str).map(str::to_string),
            incognito: map.get("incognito").and_then(Value::as_bool),
            has_tab_id: map.contains_key("tabId"),
            has_bounds: ["left", "top", "width", "height"]
                .iter()
                .any(|key| map.contains_key(*key)),
            left: map.get("left").and_then(Value::as_i64),
            top: map.get("top").and_then(Value::as_i64),
            width: map.get("width").and_then(Value::as_i64),
            height: map.get("height").and_then(Value::as_i64),
        })
    }
}

fn create(
    requests: Query<(Entity, &ExtensionCall, &CreateMethod), Added<CreateMethod>>,
    model: Single<&ExtensionModel>,
    mut sequence: Single<&mut ExtensionWindowSequence>,
    mut last_focused: Single<&mut LastFocusedExtensionWindow>,
    mut windows: Query<
        (&mut VirtualWindowSnapshot, Option<&VirtualWindowOwner>),
        With<VirtualExtensionWindow>,
    >,
    mut open_window: MessageWriter<OpenExtensionWindowRequest>,
    mut virtual_events: MessageWriter<VirtualWindowModelEvent>,
    mut commands: Commands,
) {
    let mut spawned = HashMap::<String, usize>::new();
    let mut spawned_focused: Option<(Entity, VirtualWindowSnapshot)> = None;
    for (entity, pending, method) in &requests {
        let extension_id = pending.request.caller_context.extension_id();
        let count = windows
            .iter()
            .filter(|(_, owner)| owner.is_some_and(|o| o.0 == extension_id))
            .count()
            + spawned.get(extension_id).copied().unwrap_or(0);
        let base = model
            .windows
            .iter()
            .find(|w| w.focused)
            .or_else(|| model.windows.first());
        let id = sequence.0;
        let plan = match CreateWindowPlan::try_from((method, extension_id, count, base, id)) {
            Ok(plan) => plan,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(ExtensionResponse(Err(error)));
                continue;
            }
        };
        sequence.0 = id.saturating_add(1).max(FIRST_VIRTUAL_WINDOW_ID);
        let focused = plan.focused;
        if focused {
            for (mut entry, _) in &mut windows {
                entry.focused = false;
            }
            if let Some((prev, mut prev_snap)) = spawned_focused.take() {
                prev_snap.focused = false;
                commands.entity(prev).insert(prev_snap);
            }
            last_focused.0 = Some(id);
        }
        let result = Value::from(DisclosedWindow {
            window: &plan.window,
            tabs: Vec::new(),
            populate: true,
            request: &pending.request,
            authorization: &pending.authorization,
        });
        let snapshot = VirtualWindowSnapshot::from(&plan.window);
        let preexisting = model.tabs.iter().map(|tab| tab.id).collect();
        let mut window_entity = commands.spawn((
            Name::new("Extension window"),
            VirtualExtensionWindow,
            ExtensionWindowId(id),
            VirtualWindowOwner(extension_id.to_string()),
            snapshot.clone(),
            VirtualWindowUrls(plan.urls.clone()),
            VirtualWindowTabs(Vec::new(), preexisting),
        ));
        if SUPPORTS_NATIVE_POPUPS && plan.window_type == "popup" {
            if let Some(host) = base {
                window_entity.insert(VirtualWindowHost(host.id));
            }
            if let Some(url) = plan
                .urls
                .first()
                .filter(|u| bool::from(popup::PopupUrl(u, extension_id)))
            {
                window_entity.insert(VirtualPopupUrl(url.clone()));
            }
        }
        if focused {
            spawned_focused = Some((window_entity.id(), snapshot));
        }
        *spawned.entry(extension_id.to_string()).or_insert(0) += 1;
        let owner = extension_id.to_string();
        virtual_events.write(VirtualWindowModelEvent {
            owner: owner.clone(),
            event: ExtensionModelEvent::WindowCreated(plan.window),
        });
        if focused {
            virtual_events.write(VirtualWindowModelEvent {
                owner: owner.clone(),
                event: ExtensionModelEvent::WindowFocusChanged { window_id: id },
            });
        }
        open_window.write(plan.open_request);
        commands
            .entity(entity)
            .insert(ExtensionResponse(Ok(result)));
    }
}
