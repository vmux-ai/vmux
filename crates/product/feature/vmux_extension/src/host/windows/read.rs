use std::collections::HashSet;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::{Command, SystemParam, SystemState};
use serde::Deserialize;

use crate::protocol::{ApiRequest, ExtensionApiError, ExtensionCallerContext};

use super::super::bridge::BridgeAuthorization;
use super::super::method::{
    ExtensionApiSet, ExtensionCall, ExtensionMethodPlugin, ExtensionResponse,
};
use super::super::model::{ExtensionModel, ExtensionWindowId, ExtensionWindowSnapshot};
use super::{
    ExtensionWindowSequence, FALLBACK_HOST_WINDOW_ID, FIRST_VIRTUAL_WINDOW_ID,
    VirtualExtensionWindow, VirtualPopupUrl, VirtualWindowHost, VirtualWindowOwner,
    VirtualWindowSnapshot, VirtualWindowTabs, VirtualWindowUrls, WINDOW_ID_CURRENT, WINDOW_ID_NONE,
    WindowQueryOptions, WindowUrlMatch,
};

pub(super) struct ReadPlugin;

impl Plugin for ReadPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ExtensionMethodPlugin::<GetMethod>::default(),
            ExtensionMethodPlugin::<GetCurrentMethod>::default(),
        ))
        .add_systems(
            Update,
            (
                get.run_if(any_with_component::<GetMethod>),
                get_current.run_if(any_with_component::<GetCurrentMethod>),
            )
                .in_set(ExtensionApiSet::Handle),
        );
    }
}

#[crate::method("windows.get", positional)]
#[derive(Component, Clone, Debug, Deserialize)]
struct GetMethod {
    window_id: i32,
    #[serde(default)]
    options: Option<WindowQueryOptions>,
}

#[crate::method("windows.getCurrent")]
#[derive(Component, Clone, Debug, Default, Deserialize)]
#[serde(transparent)]
struct GetCurrentMethod(WindowQueryOptions);

#[derive(SystemParam)]
pub(super) struct WindowRead<'w, 's> {
    pub(super) sequence: Single<'w, 's, &'static ExtensionWindowSequence>,
    pub(super) windows: Query<
        'w,
        's,
        (
            Entity,
            &'static ExtensionWindowId,
            &'static VirtualWindowSnapshot,
            &'static VirtualWindowUrls,
            Option<&'static VirtualWindowOwner>,
            Option<&'static VirtualWindowHost>,
            Option<&'static VirtualPopupUrl>,
        ),
        With<VirtualExtensionWindow>,
    >,
    pub(super) tabs: Query<
        'w,
        's,
        (
            Entity,
            &'static ExtensionWindowId,
            &'static mut VirtualWindowTabs,
        ),
        With<VirtualExtensionWindow>,
    >,
}

impl WindowRead<'_, '_> {
    pub(super) fn current_id(
        &self,
        caller: &ExtensionCallerContext,
        model: &ExtensionModel,
    ) -> Option<i32> {
        let ext = caller.extension_id();
        if let Some(caller_url) = caller.url()
            && let Some(id) = self
                .windows
                .iter()
                .filter(|(_, _, _, urls, owner, ..)| {
                    owner.is_some_and(|o| o.0 == ext)
                        && urls
                            .0
                            .iter()
                            .any(|u| WindowUrlMatch(u).page_matches(caller_url))
                })
                .map(|(_, wid, ..)| wid.0)
                .min()
        {
            return Some(id);
        }
        self.windows
            .iter()
            .filter(|(_, _, snap, _, owner, ..)| snap.focused && owner.is_some_and(|o| o.0 == ext))
            .map(|(_, wid, ..)| wid.0)
            .min()
            .or_else(|| model.windows.iter().find(|w| w.focused).map(|w| w.id))
            .or_else(|| model.windows.first().map(|w| w.id))
            .or(Some(FALLBACK_HOST_WINDOW_ID))
    }

    pub(super) fn resolve_id(
        &self,
        id: i32,
        caller: &ExtensionCallerContext,
        model: &ExtensionModel,
    ) -> Result<i32, ExtensionApiError> {
        if matches!(id, WINDOW_ID_NONE | WINDOW_ID_CURRENT) {
            return self.current_id(caller, model).ok_or_else(|| {
                ExtensionApiError::new("window_not_found", "current window is unavailable")
            });
        }
        if id < 0 {
            return Err(ExtensionApiError::new(
                "invalid_arguments",
                "windowId is invalid",
            ));
        }
        Ok(id)
    }

    pub(super) fn refresh_tabs(
        &mut self,
        entity: Entity,
        window_id: i32,
        urls: &[String],
        has_popup: bool,
        model: &ExtensionModel,
        claimed: &mut HashSet<i32>,
    ) -> bool {
        let Ok((_, _, mut tabs)) = self.tabs.get_mut(entity) else {
            return false;
        };
        tabs.0.retain(|id| model.tabs.iter().any(|t| t.id == *id));
        claimed.extend(tabs.0.iter().copied());
        for tab in &model.tabs {
            if tab.window_id == window_id && !claimed.contains(&tab.id) {
                tabs.0.push(tab.id);
                claimed.insert(tab.id);
            }
        }
        for url in urls.iter().skip(usize::from(has_popup)) {
            if let Some(tab) = model.tabs.iter().find(|t| {
                !claimed.contains(&t.id)
                    && !tabs.1.contains(&t.id)
                    && WindowUrlMatch(url).same_document(&t.url)
            }) {
                tabs.0.push(tab.id);
                claimed.insert(tab.id);
            }
        }
        tabs.0.sort_unstable();
        tabs.0.dedup();
        true
    }
}

pub(super) struct ReadWindowResponse {
    pub(super) entity: Entity,
    pub(super) id: i32,
    pub(super) options: Option<WindowQueryOptions>,
    pub(super) request: ApiRequest,
    pub(super) authorization: BridgeAuthorization,
}

impl Command for ReadWindowResponse {
    type Out = ();

    fn apply(self, world: &mut World) {
        let mut state = SystemState::<(Single<&ExtensionModel>, WindowRead)>::new(world);
        let Ok((model, mut reader)) = state.get_mut(world) else {
            return;
        };
        let not_found = |msg| ExtensionApiError::new("window_not_found", msg);
        let populate = self
            .options
            .as_ref()
            .is_some_and(|options| options.populate);
        let mut claimed: HashSet<i32> = reader
            .tabs
            .iter()
            .filter(|(_, wid, _)| wid.0 != self.id)
            .flat_map(|(_, _, tabs)| tabs.0.iter().copied())
            .collect();
        let response = if let Some((entity, _, snapshot, urls, owner, _, popup_url)) =
            reader.windows.iter().find(|(_, wid, ..)| wid.0 == self.id)
        {
            if !owner.is_some_and(|owner| owner.0 == self.request.caller_context.extension_id()) {
                Err(not_found("extension window is unavailable"))
            } else {
                let (urls, snapshot, has_popup) =
                    (urls.0.clone(), snapshot.clone(), popup_url.is_some());
                if !reader.refresh_tabs(entity, self.id, &urls, has_popup, &model, &mut claimed) {
                    Err(not_found("extension window is unavailable"))
                } else {
                    let materialized = ExtensionWindowSnapshot::from((&snapshot, self.id));
                    if self
                        .options
                        .as_ref()
                        .is_some_and(|options| !options.matches_window(&materialized))
                    {
                        Err(not_found("window type is filtered out"))
                    } else {
                        let tab_snapshots = reader.tabs.get(entity).map_or_else(
                            |_| Vec::new(),
                            |(_, _, tabs)| {
                                tabs.0
                                    .iter()
                                    .filter_map(|tab_id| {
                                        model.tabs.iter().find(|t| t.id == *tab_id).cloned()
                                    })
                                    .collect()
                            },
                        );
                        Ok(materialized.disclosed_value(
                            tab_snapshots,
                            populate,
                            &self.request,
                            &self.authorization,
                        ))
                    }
                }
            }
        } else {
            let window = model
                .windows
                .iter()
                .find(|window| window.id == self.id)
                .cloned()
                .unwrap_or_else(|| ExtensionWindowSnapshot::fallback(self.id));
            if self
                .options
                .as_ref()
                .is_some_and(|options| !options.matches_window(&window))
            {
                Err(not_found("window type is filtered out"))
            } else {
                let tabs = model
                    .tabs
                    .iter()
                    .filter(|tab| tab.window_id == self.id)
                    .cloned()
                    .collect();
                Ok(window.disclosed_value(tabs, populate, &self.request, &self.authorization))
            }
        };
        if let Ok(mut entity) = world.get_entity_mut(self.entity) {
            entity.insert(ExtensionResponse(response));
        }
    }
}

fn get(
    requests: Query<(Entity, &ExtensionCall, &GetMethod), Added<GetMethod>>,
    model: Single<&ExtensionModel>,
    reader: WindowRead,
    mut commands: Commands,
) {
    for (entity, pending, method) in &requests {
        let resolved = reader
            .resolve_id(method.window_id, &pending.request.caller_context, &model)
            .and_then(|id| {
                if reader.windows.iter().any(|(_, wid, ..)| wid.0 == id)
                    || model.windows.iter().any(|window| window.id == id)
                {
                    Ok(id)
                } else if id >= FIRST_VIRTUAL_WINDOW_ID && id < reader.sequence.0 {
                    Err(ExtensionApiError::new(
                        "window_not_found",
                        "extension window is unavailable",
                    ))
                } else {
                    Ok(model
                        .windows
                        .iter()
                        .find(|w| w.focused)
                        .or_else(|| model.windows.first())
                        .map_or(id, |w| w.id))
                }
            });
        match resolved {
            Ok(id) => commands.queue(ReadWindowResponse {
                entity,
                id,
                options: method.options.clone(),
                request: pending.request.clone(),
                authorization: pending.authorization.clone(),
            }),
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(ExtensionResponse(Err(error)));
            }
        }
    }
}

fn get_current(
    requests: Query<(Entity, &ExtensionCall, &GetCurrentMethod), Added<GetCurrentMethod>>,
    model: Single<&ExtensionModel>,
    reader: WindowRead,
    mut commands: Commands,
) {
    for (entity, pending, method) in &requests {
        match reader.current_id(&pending.request.caller_context, &model) {
            Some(id) => commands.queue(ReadWindowResponse {
                entity,
                id,
                options: Some(method.0.clone()),
                request: pending.request.clone(),
                authorization: pending.authorization.clone(),
            }),
            None => {
                commands
                    .entity(entity)
                    .insert(ExtensionResponse(Err(ExtensionApiError::new(
                        "window_not_found",
                        "current window is unavailable",
                    ))));
            }
        }
    }
}
