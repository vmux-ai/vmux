use std::collections::HashSet;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_math::prelude::*;
use bevy_window::prelude::*;
use bevy_window::{MonitorSelection, WindowMode, WindowPosition};
use vmux_contract::layout::stack::{CloseStackReason, CloseStackRequest, Stack};
use vmux_ecs::{LastActivatedAt, PageMetadata, PipelinePlugin, PresentSet};

use crate::platform::SUPPORTS_NATIVE_POPUPS;

use super::super::manager_page::popup;
use super::super::model::{ExtensionModel, ExtensionTabId, ExtensionWindowId};
use super::super::project::ExtensionProjectionSet;
use super::super::{DrainBridgeSet, SyncWindowsSet};
use super::read::RefreshedVirtualTabs;
use super::{
    CloseExtensionWindowRequest, ExtensionWindowSequence, LastFocusedExtensionWindow,
    MatchingPageUrl, OpenExtensionWindowRequest, SameDocumentUrl, UpdateHostWindowRequest,
    VirtualExtensionWindow, VirtualPopupUrl, VirtualWindowTabs, VirtualWindowUrls,
    WindowRequestSet,
};

pub(super) struct LifecyclePlugin;

impl Plugin for LifecyclePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PipelinePlugin)
            .add_systems(Startup, spawn)
            .add_systems(
                Update,
                (open, route_close, host_update)
                    .chain()
                    .in_set(WindowRequestSet)
                    .after(DrainBridgeSet),
            )
            .add_systems(
                PostUpdate,
                sync.in_set(SyncWindowsSet)
                    .in_set(PresentSet::Present)
                    .after(ExtensionProjectionSet)
                    .run_if(any_with_component::<VirtualExtensionWindow>),
            );
    }
}

fn spawn(mut commands: Commands) {
    commands.spawn((
        Name::new("Extension windows"),
        ExtensionWindowSequence::default(),
        LastFocusedExtensionWindow::default(),
    ));
}

fn open(
    mut requests: PopulatedMessageReader<OpenExtensionWindowRequest>,
    mut popup_requests: MessageWriter<popup::OpenRequest>,
    mut stack_requests: MessageWriter<vmux_contract::OpenRequest>,
) {
    for request in requests.read() {
        let mut urls = request.urls.iter().cloned();
        if SUPPORTS_NATIVE_POPUPS
            && request.window_type == "popup"
            && let Some(url) = urls.next()
        {
            if let Some(url) = url {
                if bool::from(popup::PopupUrl(&url, &request.extension_id)) {
                    popup_requests.write(popup::OpenRequest {
                        extension_id: request.extension_id.clone(),
                        url,
                        window_id: request.window_id,
                        host_window_id: request.host_window_id,
                    });
                } else {
                    stack_requests.write(vmux_contract::OpenRequest {
                        url: Some(url),
                        policy: vmux_contract::OpenPolicy::ReplaceStartup,
                    });
                }
            } else {
                stack_requests.write(vmux_contract::OpenRequest {
                    url: None,
                    policy: vmux_contract::OpenPolicy::ReplaceStartup,
                });
            }
        }
        for url in urls {
            stack_requests.write(vmux_contract::OpenRequest {
                url,
                policy: vmux_contract::OpenPolicy::ReplaceStartup,
            });
        }
    }
}

fn route_close(
    mut requests: PopulatedMessageReader<CloseExtensionWindowRequest>,
    tab_ids: Query<(Entity, &ExtensionTabId)>,
    stacks: Query<(Entity, &PageMetadata, Option<&LastActivatedAt>), With<Stack>>,
    mut close_requests: MessageWriter<CloseStackRequest>,
    mut popup_requests: MessageWriter<popup::CloseRequest>,
) {
    for request in requests.read() {
        if let Some(window_id) = request.window_id {
            popup_requests.write(popup::CloseRequest { window_id });
        }
        let mut targets = HashSet::new();
        for tab_id in &request.tab_ids {
            if let Some(entity) = tab_ids
                .iter()
                .find_map(|(entity, id)| (id.0 == *tab_id).then_some(entity))
                && stacks.contains(entity)
            {
                targets.insert(entity);
            }
        }
        if targets.is_empty() {
            for (entity, metadata, _) in &stacks {
                if metadata.url.starts_with("chrome-extension://")
                    && request
                        .urls
                        .iter()
                        .any(|expected| bool::from(SameDocumentUrl(expected, &metadata.url)))
                {
                    targets.insert(entity);
                }
            }
        }
        if targets.is_empty()
            && let Some(entity) = stacks
                .iter()
                .filter(|(_, metadata, _)| {
                    metadata.url.starts_with("chrome-extension://")
                        && request
                            .urls
                            .iter()
                            .any(|expected| bool::from(MatchingPageUrl(expected, &metadata.url)))
                })
                .max_by_key(|(_, _, activated)| activated.map_or(0, |activated| activated.0))
                .map(|(entity, _, _)| entity)
        {
            targets.insert(entity);
        }
        for stack in targets {
            close_requests.write(CloseStackRequest {
                stack,
                reason: CloseStackReason::Tidying,
            });
        }
    }
}

fn sync(
    model: Single<Ref<ExtensionModel>>,
    mut windows: Query<
        (
            Entity,
            &ExtensionWindowId,
            &VirtualWindowUrls,
            Option<&VirtualPopupUrl>,
            &mut VirtualWindowTabs,
        ),
        With<VirtualExtensionWindow>,
    >,
) {
    if !model.is_changed() {
        return;
    }
    let mut ordered = Vec::new();
    for (entity, wid, ..) in &windows {
        ordered.push((wid.0, entity));
    }
    ordered.sort_unstable_by_key(|(id, _)| *id);
    let mut claimed = HashSet::new();
    for (_, entity) in ordered {
        let Ok((_, wid, urls, popup_url, mut tabs)) = windows.get_mut(entity) else {
            continue;
        };
        let next_tabs = RefreshedVirtualTabs::from((
            &*tabs,
            wid.0,
            urls.0.as_slice(),
            popup_url.is_some(),
            &**model,
            &claimed,
        ))
        .0;
        claimed.extend(next_tabs.iter().copied());
        tabs.0 = next_tabs;
    }
}

fn host_update(
    mut requests: PopulatedMessageReader<UpdateHostWindowRequest>,
    mut native_windows: Query<(&ExtensionWindowId, &mut Window)>,
) {
    for request in requests.read() {
        let Some((_, mut window)) = native_windows
            .iter_mut()
            .find(|(id, _)| id.0 == request.window_id)
        else {
            continue;
        };
        if request.left.is_some() || request.top.is_some() {
            let current = match window.position {
                WindowPosition::At(position) => position,
                _ => IVec2::ZERO,
            };
            window.position = WindowPosition::At(IVec2::new(
                request.left.unwrap_or(current.x),
                request.top.unwrap_or(current.y),
            ));
        }
        if request.width.is_some() || request.height.is_some() {
            let width = request
                .width
                .map_or(window.resolution.width(), |width| width as f32);
            let height = request
                .height
                .map_or(window.resolution.height(), |height| height as f32);
            window.resolution.set(width, height);
        }
        match request.state.as_deref() {
            Some("fullscreen") => {
                window.mode = WindowMode::BorderlessFullscreen(MonitorSelection::Current);
            }
            Some("normal") => window.mode = WindowMode::Windowed,
            _ => {}
        }
    }
}
