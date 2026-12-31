use std::collections::HashSet;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ApplyDeferred;
use bevy_math::prelude::*;
use bevy_time::prelude::*;
use bevy_transform::prelude::*;
use vmux_api::VmuxRoute;
use vmux_cef::prelude::{
    BinIpcBlocked, WebviewOpaqueWindowedBackground, WebviewSize, WebviewWindowed,
};
use vmux_contract::{PageNavigation, PageOpenError, PageOpenHandled, PageOpenTask};
use vmux_ecs::page::{
    HostHistory, HostHistoryObserve, HostHistorySet, HostHistoryTraversed, HostedPage, HostsPage,
    PageManifest, PageManifestMetadata, PagePlacement, PagePlugin,
};
use vmux_ecs::{
    PageIdentity, PageMetadata, PageOpenId, PageOpenRequest, PageOpenSet, PageOpenTarget,
};
use vmux_flex::prelude::Visibility;

use crate::PendingWebviewReveal;
use crate::cef::{Browser, HostedPageBundle};
use crate::page_slot::{Current, PageSlotPlugin};
use crate::stack::Stack;
use crate::warm_page::PrewarmPageOpenSet;

use super::handoff::HandoffPlugin;
use super::{
    RetiredSurface, StackSurface, Surface, SurfaceBlocked, SurfaceCancelRequest, SurfaceHandoff,
    SurfaceHandoffFailed, SurfacePaintReady, SurfacePresentationReady, SurfaceTransitionReady,
};

pub struct HostedPagePlugin;

impl Plugin for HostedPagePlugin {
    fn build(&self, app: &mut App) {
        app.register_required_components::<SurfaceBlocked, BinIpcBlocked>()
            .register_required_components::<Surface, WebviewWindowed>()
            .register_required_components::<Surface, WebviewOpaqueWindowedBackground>()
            .register_required_components::<Surface, Transform>()
            .register_required_components_with::<Surface, WebviewSize>(|| {
                WebviewSize(Vec2::new(1280.0, 720.0))
            })
            .add_plugins((PageSlotPlugin, HandoffPlugin))
            .add_message::<PageOpenRequest>()
            .add_message::<ReuseHostedSurface>()
            .add_observer(cancel)
            .add_systems(First, retire_surfaces)
            .add_systems(
                Update,
                (ApplyDeferred, open, reuse)
                    .chain()
                    .in_set(PageOpenSet::HandleKnownPages)
                    .after(PageOpenSet::ResolveTarget)
                    .after(PrewarmPageOpenSet),
            )
            .add_systems(Update, open_traversed_history.in_set(HostHistorySet::Apply))
            .add_systems(Update, record_history.in_set(HostHistorySet::Record));
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<PagePlugin>(),
            "HostedPagePlugin requires vmux_ecs::page::PagePlugin"
        );
    }
}

#[derive(Message)]
struct ReuseHostedSurface {
    browser: Entity,
    pending: bool,
    previous: Vec<Entity>,
    navigation: PageOpenId,
    metadata: PageMetadata,
}

fn cancel(
    request: On<SurfaceCancelRequest>,
    parents: Query<&ChildOf>,
    currents: Query<&Current>,
    mut handoffs: Query<&mut SurfaceHandoff>,
    mut commands: Commands,
) {
    let surface = request.event().webview;
    let Ok(parent) = parents.get(surface) else {
        return;
    };
    let Ok(current) = currents.get(parent.parent()) else {
        return;
    };
    if current.surface.is_none_or(|committed| committed == surface) {
        return;
    }
    let Ok(mut handoff) = handoffs.get_mut(surface) else {
        return;
    };
    handoff.error_fallback = true;
    commands.entity(surface).insert(SurfaceHandoffFailed);
}

fn open(
    tasks: Populated<(Entity, &PageOpenTask), (Without<PageOpenHandled>, Without<PageOpenError>)>,
    stacks: Query<(&PageNavigation, Has<HostHistory>, Option<&Children>)>,
    pages: Query<&HostedPage>,
    manifests: Query<&PageManifest>,
    hosted_browsers: Query<(&Surface, Has<SurfaceHandoff>), (With<Browser>, With<HostsPage>)>,
    mut reuse_requests: MessageWriter<ReuseHostedSurface>,
    time: Res<Time>,
    mut commands: Commands,
) {
    let mut opened = HashSet::new();

    for (task_entity, task) in &tasks {
        let Ok((navigation, has_history, stack_children)) = stacks.get(task.stack) else {
            continue;
        };
        if navigation.0 != task.id {
            continue;
        }
        let mut selected = None;
        let mut score = (false, 0);
        for page in &pages {
            let Some(specificity) = Option::<(bool, usize)>::from(vmux_api::RouteMatch(
                vmux_api::RoutePattern::from((page.url, page.owns_subtree)),
                &task.url,
            )) else {
                continue;
            };
            if selected.is_none() || specificity >= score {
                selected = Some(page);
                score = specificity;
            }
        }
        let Some((page_url, owns_subtree, page_title)) =
            selected.map(|page| (page.url, page.owns_subtree, page.title))
        else {
            continue;
        };
        if !opened.insert(task.stack) {
            continue;
        }
        let next = PageManifestMetadata::from((manifests.iter(), task.url.as_str(), page_title)).0;
        if !has_history {
            commands.entity(task.stack).insert(HostHistory::default());
        }
        let existing = stack_children.and_then(|children| {
            children
                .iter()
                .filter_map(|child| {
                    let (surface, pending) = hosted_browsers.get(child).ok()?;
                    (bool::from(vmux_api::RouteMatch(
                        vmux_api::RoutePattern::from((page_url, owns_subtree)),
                        &surface.0,
                    )) || PagePlacement::reuses_urls(manifests.iter(), &task.url, &surface.0))
                    .then_some((child, pending))
                })
                .max_by_key(|(_, pending)| *pending)
        });
        let except = existing.map(|(browser, _)| browser);
        let previous: Vec<Entity> = stack_children
            .map(|children| children.iter().filter(|&c| Some(c) != except).collect())
            .unwrap_or_default();
        for surface in &previous {
            commands.entity(*surface).try_insert(SurfaceBlocked);
        }
        if let Some((browser, pending)) = existing {
            reuse_requests.write(ReuseHostedSurface {
                browser,
                pending,
                previous,
                navigation: task.id,
                metadata: next,
            });
        } else {
            commands
                .spawn((
                    HostedPageBundle::from((&task.url, &next.title, next.icon.clone())),
                    SurfaceHandoff::from((previous, task.id, 0, time.elapsed())),
                    ChildOf(task.stack),
                ))
                .insert(Visibility::Hidden);
        }
        commands.entity(task_entity).insert(PageOpenHandled);
    }
}

fn reuse(
    mut requests: PopulatedMessageReader<ReuseHostedSurface>,
    mut metadata_q: Query<&mut PageMetadata>,
    mut handoffs: Query<&mut SurfaceHandoff>,
    time: Res<Time>,
    mut commands: Commands,
) {
    let now = time.elapsed();
    for request in requests.read() {
        let fallback = if request.pending {
            None
        } else {
            metadata_q
                .get_mut(request.browser)
                .ok()
                .map(|current| current.clone())
        };
        if let Ok(mut current) = metadata_q.get_mut(request.browser) {
            *current = request.metadata.clone();
        } else {
            commands
                .entity(request.browser)
                .insert(request.metadata.clone());
        }
        if request.pending {
            if let Ok(mut handoff) = handoffs.get_mut(request.browser) {
                for surface in &request.previous {
                    if !handoff.previous.contains(surface) {
                        handoff.previous.push(*surface);
                    }
                }
                handoff.navigation = request.navigation;
                handoff.navigation_started = false;
                handoff.started_at = now;
            }
        } else {
            commands.entity(request.browser).insert(SurfaceHandoff {
                retain_visible: true,
                fallback,
                ..SurfaceHandoff::from((request.previous.clone(), request.navigation, 0, now))
            });
        }
        commands.entity(request.browser).remove::<(
            SurfacePaintReady,
            SurfacePresentationReady,
            SurfaceTransitionReady,
            SurfaceHandoffFailed,
            PendingWebviewReveal,
            PageIdentity,
            SurfaceBlocked,
            BinIpcBlocked,
        )>();
        commands.trigger(vmux_ecs::UiPageReady {
            page: request.browser,
        });
    }
}

fn retire_surfaces(retired: Populated<Entity, With<RetiredSurface>>, mut commands: Commands) {
    for entity in &retired {
        if let Ok(mut entity) = commands.get_entity(entity) {
            entity.try_despawn();
        }
    }
}

fn open_traversed_history(
    mut traversed: PopulatedMessageReader<HostHistoryTraversed>,
    stacks: Query<(), With<Stack>>,
    mut requests: MessageWriter<PageOpenRequest>,
) {
    for event in traversed.read() {
        if !stacks.contains(event.webview) {
            continue;
        }
        requests.write(PageOpenRequest {
            target: PageOpenTarget::Stack(event.webview),
            url: event.entry.url.clone(),
            request_id: None,
        });
    }
}

fn record_history(
    stacks: Populated<(Entity, &PageMetadata, &HostHistory), (With<Stack>, Changed<PageMetadata>)>,
    surfaces: StackSurface,
    mut observations: MessageWriter<HostHistoryObserve>,
) {
    for (entity, metadata, history) in &stacks {
        if let Some(surface) = surfaces.current(entity)
            && !surfaces.is_settled(entity, surface)
        {
            continue;
        }
        if VmuxRoute::try_from(metadata.url.as_str()).is_err()
            || history
                .entries
                .get(history.cursor)
                .is_some_and(|entry| entry.url == metadata.url && entry.top_line == 0)
        {
            continue;
        }
        observations.write(HostHistoryObserve {
            webview: entity,
            url: metadata.url.clone(),
            top_line: 0,
        });
    }
}
