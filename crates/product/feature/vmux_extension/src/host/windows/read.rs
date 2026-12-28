use std::collections::HashSet;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::{Command, SystemState};
use serde::Deserialize;

use crate::protocol::{ApiRequest, ExtensionApiError, ExtensionCallerContext};

use super::super::bridge::BridgeAuthorization;
use super::super::method::{
    ExtensionApiSet, ExtensionCall, ExtensionMethodPlugin, ExtensionResponse,
};
use super::super::model::{ExtensionModel, ExtensionWindowId, ExtensionWindowSnapshot};
use super::{
    ExtensionWindowSequence, FALLBACK_HOST_WINDOW_ID, FIRST_VIRTUAL_WINDOW_ID,
    VirtualExtensionWindow, VirtualPopupUrl, VirtualWindowOwner, VirtualWindowSnapshot,
    VirtualWindowTabs, VirtualWindowUrls, WINDOW_ID_CURRENT, WINDOW_ID_NONE, WindowQueryOptions,
    WindowUrlMatch,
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

#[derive(Clone, Copy)]
pub(super) struct CurrentWindowId(pub(super) Option<i32>);

impl<'a>
    From<(
        &[(i32, bool, &'a [String], Option<&'a str>)],
        &ExtensionCallerContext,
        &ExtensionModel,
    )> for CurrentWindowId
{
    fn from(
        (windows, caller, model): (
            &[(i32, bool, &'a [String], Option<&'a str>)],
            &ExtensionCallerContext,
            &ExtensionModel,
        ),
    ) -> Self {
        let ext = caller.extension_id();
        if let Some(caller_url) = caller.url()
            && let Some(id) = windows
                .iter()
                .filter(|(_, _, urls, owner)| {
                    *owner == Some(ext)
                        && urls
                            .iter()
                            .any(|u| WindowUrlMatch(u).page_matches(caller_url))
                })
                .map(|(wid, ..)| *wid)
                .min()
        {
            return Self(Some(id));
        }
        Self(
            windows
                .iter()
                .filter(|(_, focused, _, owner)| *focused && *owner == Some(ext))
                .map(|(wid, ..)| *wid)
                .min()
                .or_else(|| model.windows.iter().find(|w| w.focused).map(|w| w.id))
                .or_else(|| model.windows.first().map(|w| w.id))
                .or(Some(FALLBACK_HOST_WINDOW_ID)),
        )
    }
}

#[derive(Clone, Copy)]
pub(super) struct ResolvedWindowId(pub(super) i32);

impl<'a>
    TryFrom<(
        i32,
        &[(i32, bool, &'a [String], Option<&'a str>)],
        &ExtensionCallerContext,
        &ExtensionModel,
    )> for ResolvedWindowId
{
    type Error = ExtensionApiError;

    fn try_from(
        (id, windows, caller, model): (
            i32,
            &[(i32, bool, &'a [String], Option<&'a str>)],
            &ExtensionCallerContext,
            &ExtensionModel,
        ),
    ) -> Result<Self, Self::Error> {
        if matches!(id, WINDOW_ID_NONE | WINDOW_ID_CURRENT) {
            return CurrentWindowId::from((windows, caller, model))
                .0
                .map(Self)
                .ok_or_else(|| {
                    ExtensionApiError::new("window_not_found", "current window is unavailable")
                });
        }
        if id < 0 {
            return Err(ExtensionApiError::new(
                "invalid_arguments",
                "windowId is invalid",
            ));
        }
        Ok(Self(id))
    }
}

pub(super) struct RefreshedVirtualTabs(pub(super) Vec<i32>);

impl
    From<(
        &VirtualWindowTabs,
        i32,
        &[String],
        bool,
        &ExtensionModel,
        &HashSet<i32>,
    )> for RefreshedVirtualTabs
{
    fn from(
        (existing, window_id, urls, has_popup, model, claimed): (
            &VirtualWindowTabs,
            i32,
            &[String],
            bool,
            &ExtensionModel,
            &HashSet<i32>,
        ),
    ) -> Self {
        let mut next: Vec<i32> = existing
            .0
            .iter()
            .copied()
            .filter(|id| model.tabs.iter().any(|t| t.id == *id))
            .collect();
        let mut used = claimed.clone();
        used.extend(next.iter().copied());
        for tab in &model.tabs {
            if tab.window_id == window_id && !used.contains(&tab.id) {
                next.push(tab.id);
                used.insert(tab.id);
            }
        }
        for url in urls.iter().skip(usize::from(has_popup)) {
            if let Some(tab) = model.tabs.iter().find(|t| {
                !used.contains(&t.id)
                    && !existing.1.contains(&t.id)
                    && WindowUrlMatch(url).same_document(&t.url)
            }) {
                next.push(tab.id);
                used.insert(tab.id);
            }
        }
        next.sort_unstable();
        next.dedup();
        Self(next)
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
        let mut state = SystemState::<(
            Single<&ExtensionModel>,
            Query<
                (
                    Entity,
                    &ExtensionWindowId,
                    &VirtualWindowSnapshot,
                    &VirtualWindowUrls,
                    Option<&VirtualWindowOwner>,
                    Option<&VirtualPopupUrl>,
                    &mut VirtualWindowTabs,
                ),
                With<VirtualExtensionWindow>,
            >,
        )>::new(world);
        let Ok((model, mut windows)) = state.get_mut(world) else {
            return;
        };
        let not_found = |msg| ExtensionApiError::new("window_not_found", msg);
        let populate = self
            .options
            .as_ref()
            .is_some_and(|options| options.populate);
        let claimed: HashSet<i32> = windows
            .iter()
            .filter(|(_, wid, ..)| wid.0 != self.id)
            .flat_map(|(_, _, _, _, _, _, tabs)| tabs.0.iter().copied())
            .collect();
        let target_entity = windows
            .iter()
            .find_map(|(entity, wid, ..)| (wid.0 == self.id).then_some(entity));
        let response = if let Some(entity) = target_entity
            && let Ok((_, _, snapshot, urls, owner, popup_url, mut tabs)) = windows.get_mut(entity)
        {
            if !owner.is_some_and(|owner| owner.0 == self.request.caller_context.extension_id()) {
                Err(not_found("extension window is unavailable"))
            } else {
                let next_tabs = RefreshedVirtualTabs::from((
                    &*tabs,
                    self.id,
                    urls.0.as_slice(),
                    popup_url.is_some(),
                    *model,
                    &claimed,
                ))
                .0;
                tabs.0 = next_tabs;
                let materialized = ExtensionWindowSnapshot::from((snapshot, self.id));
                if self
                    .options
                    .as_ref()
                    .is_some_and(|options| !options.matches_window(&materialized))
                {
                    Err(not_found("window type is filtered out"))
                } else {
                    let tab_snapshots = tabs
                        .0
                        .iter()
                        .filter_map(|tab_id| model.tabs.iter().find(|t| t.id == *tab_id).cloned())
                        .collect();
                    Ok(materialized.disclosed_value(
                        tab_snapshots,
                        populate,
                        &self.request,
                        &self.authorization,
                    ))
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
    sequence: Single<&ExtensionWindowSequence>,
    windows: Query<
        (
            &ExtensionWindowId,
            &VirtualWindowSnapshot,
            &VirtualWindowUrls,
            Option<&VirtualWindowOwner>,
        ),
        With<VirtualExtensionWindow>,
    >,
    mut commands: Commands,
) {
    let entries: Vec<_> = windows
        .iter()
        .map(|(wid, snap, urls, owner)| {
            (
                wid.0,
                snap.focused,
                urls.0.as_slice(),
                owner.map(|o| o.0.as_str()),
            )
        })
        .collect();
    for (entity, pending, method) in &requests {
        let resolved = ResolvedWindowId::try_from((
            method.window_id,
            entries.as_slice(),
            &pending.request.caller_context,
            *model,
        ))
        .map(|r| r.0)
        .and_then(|id| {
            if entries.iter().any(|(wid, ..)| *wid == id)
                || model.windows.iter().any(|window| window.id == id)
            {
                Ok(id)
            } else if id >= FIRST_VIRTUAL_WINDOW_ID && id < sequence.0 {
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
    windows: Query<
        (
            &ExtensionWindowId,
            &VirtualWindowSnapshot,
            &VirtualWindowUrls,
            Option<&VirtualWindowOwner>,
        ),
        With<VirtualExtensionWindow>,
    >,
    mut commands: Commands,
) {
    let entries: Vec<_> = windows
        .iter()
        .map(|(wid, snap, urls, owner)| {
            (
                wid.0,
                snap.focused,
                urls.0.as_slice(),
                owner.map(|o| o.0.as_str()),
            )
        })
        .collect();
    for (entity, pending, method) in &requests {
        match CurrentWindowId::from((entries.as_slice(), &pending.request.caller_context, *model)).0
        {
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
