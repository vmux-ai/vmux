use std::collections::HashSet;

use bevy::prelude::*;
use bevy::window::{MonitorSelection, WindowMode, WindowPosition};
use vmux_ecs::{LastActivatedAt, PageMetadata, PipelinePlugin, PresentSet};
use vmux_layout::stack::{CloseStackRequest, Stack};

use crate::platform::{ExtensionPlatform, Host};

use super::super::manager_page::popup;
use super::super::model::{ExtensionModel, ExtensionTabId, ExtensionWindowId};
use super::super::project::ExtensionProjectionSet;
use super::super::{DrainBridgeSet, SyncWindowsSet};
use super::{
    CloseExtensionWindowRequest, ExtensionWindowSequence, LastFocusedExtensionWindow,
    OpenExtensionWindowRequest, UpdateHostWindowRequest, VirtualExtensionWindow, VirtualPopupUrl,
    VirtualWindowTabsAccess, VirtualWindowUrls, WindowRequestSet, WindowUrlMatch,
};

pub(super) struct LifecyclePlugin;

impl Plugin for LifecyclePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PipelinePlugin)
            .add_systems(Startup, spawn)
            .add_systems(
                Update,
                (
                    open.run_if(on_message::<OpenExtensionWindowRequest>),
                    route_close.run_if(on_message::<CloseExtensionWindowRequest>),
                    host_update.run_if(on_message::<UpdateHostWindowRequest>),
                )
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
    mut requests: MessageReader<OpenExtensionWindowRequest>,
    mut popup_requests: MessageWriter<popup::OpenRequest>,
    mut stack_requests: MessageWriter<vmux_layout::stack::OpenRequest>,
) {
    for request in requests.read() {
        let mut urls = request.urls.iter().cloned();
        if Host::supports_native_popups()
            && request.window_type == "popup"
            && let Some(url) = urls.next()
        {
            if let Some(url) = url {
                if popup::PopupUrl(&url).owned_by(&request.extension_id) {
                    popup_requests.write(popup::OpenRequest {
                        extension_id: request.extension_id.clone(),
                        url,
                        window_id: request.window_id,
                        host_window_id: request.host_window_id,
                    });
                } else {
                    stack_requests.write(vmux_layout::stack::OpenRequest {
                        url: Some(url),
                        policy: vmux_layout::stack::OpenPolicy::ReplaceStartup,
                    });
                }
            } else {
                stack_requests.write(vmux_layout::stack::OpenRequest {
                    url: None,
                    policy: vmux_layout::stack::OpenPolicy::ReplaceStartup,
                });
            }
        }
        for url in urls {
            stack_requests.write(vmux_layout::stack::OpenRequest {
                url,
                policy: vmux_layout::stack::OpenPolicy::ReplaceStartup,
            });
        }
    }
}

fn route_close(
    mut requests: MessageReader<CloseExtensionWindowRequest>,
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
                        .any(|expected| WindowUrlMatch(expected).same_document(&metadata.url))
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
                            .any(|expected| WindowUrlMatch(expected).page_matches(&metadata.url))
                })
                .max_by_key(|(_, _, activated)| activated.map_or(0, |activated| activated.0))
                .map(|(entity, _, _)| entity)
        {
            targets.insert(entity);
        }
        for stack in targets {
            close_requests.write(CloseStackRequest::tidying(stack));
        }
    }
}

fn sync(
    model: Single<Ref<ExtensionModel>>,
    windows: Query<
        (
            Entity,
            &ExtensionWindowId,
            &VirtualWindowUrls,
            Option<&VirtualPopupUrl>,
        ),
        With<VirtualExtensionWindow>,
    >,
    mut tabs: VirtualWindowTabsAccess,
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
        let Ok((_, wid, urls, popup_url)) = windows.get(entity) else {
            continue;
        };
        tabs.refresh(
            entity,
            wid.0,
            &urls.0,
            popup_url.is_some(),
            &model,
            &mut claimed,
        );
    }
}

fn host_update(
    mut requests: MessageReader<UpdateHostWindowRequest>,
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
