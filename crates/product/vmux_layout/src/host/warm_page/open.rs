use std::collections::HashSet;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_time::prelude::*;
use vmux_cef::prelude::BinIpcBlocked;
use vmux_contract::{PageNavigation, PageOpenError, PageOpenHandled, PageOpenTask};
use vmux_ecs::page::{
    HostHistory, HostsPage, PageManifest, PageManifestMetadata, PrewarmMatch, PrewarmPage,
    PrewarmedPage,
};
use vmux_ecs::{KeyboardOwner, PageIdentity, PageMetadata, PageOpenId, PageOpenSet};
use vmux_flex::prelude::*;

use crate::PendingWebviewReveal;
use crate::cef::{Browser, HostedPageBundle};
use crate::hosted_page::{
    SurfaceBlocked, SurfaceHandoff, SurfaceHandoffFailed, SurfacePaintReady,
    SurfacePresentationReady, SurfaceTransitionReady,
};

use super::PrewarmPageOpenSet;
use super::pool::{RendererPool, WarmPageSpare};

pub(super) struct OpenPlugin;

impl Plugin for OpenPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ReuseWarmSurface>()
            .add_message::<AttachWarmSurface>()
            .add_systems(
                Update,
                (claim, reuse, attach_or_spawn)
                    .chain()
                    .in_set(PageOpenSet::HandleKnownPages)
                    .in_set(PrewarmPageOpenSet),
            );
    }
}

#[derive(Message)]
struct ReuseWarmSurface {
    navigation: PageOpenId,
    existing: Entity,
    pending: bool,
    next: PageMetadata,
    previous: Vec<Entity>,
}

#[derive(Message)]
struct AttachWarmSurface {
    task_entity: Entity,
    stack: Entity,
    navigation: PageOpenId,
    task_url: String,
    page_url: &'static str,
    next: PageMetadata,
    previous: Vec<Entity>,
}

fn claim(
    pages: Populated<&PrewarmPage>,
    manifests: Query<&PageManifest>,
    tasks: Populated<(Entity, &PageOpenTask), (Without<PageOpenHandled>, Without<PageOpenError>)>,
    stacks: Query<(&PageNavigation, Has<HostHistory>, Option<&Children>)>,
    hosted_browsers: Query<(&PageMetadata, Has<SurfaceHandoff>), (With<Browser>, With<HostsPage>)>,
    mut reuse_requests: MessageWriter<ReuseWarmSurface>,
    mut attach_requests: MessageWriter<AttachWarmSurface>,
    mut commands: Commands,
) {
    let pages = pages.iter().collect::<Vec<_>>();
    let mut handled_stacks = HashSet::new();

    for (entity, task) in &tasks {
        let Ok((navigation, has_history, stack_children)) = stacks.get(task.stack) else {
            continue;
        };
        if navigation.0 != task.id {
            continue;
        }
        let Some(page) = pages
            .iter()
            .copied()
            .find(|page| PrewarmMatch::from((*page, task.url.as_str())).0)
        else {
            continue;
        };
        if handled_stacks.insert((task.stack, page.url)) {
            let next = PageManifestMetadata::from((
                manifests.iter(),
                task.url.as_str(),
                page.title.as_str(),
            ))
            .0;
            let existing = stack_children.and_then(|children| {
                children
                    .iter()
                    .filter_map(|child| {
                        let (current, pending) = hosted_browsers.get(child).ok()?;
                        PrewarmMatch::from((page, current.url.as_str()))
                            .0
                            .then_some((child, pending))
                    })
                    .max_by_key(|(_, pending)| *pending)
            });
            if !has_history {
                commands.entity(task.stack).insert(HostHistory::default());
            }
            let except = existing.map(|(surface, _)| surface);
            let previous = stack_children
                .map(|children| {
                    children
                        .iter()
                        .filter(|child| Some(*child) != except)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            for surface in &previous {
                commands.entity(*surface).try_insert(SurfaceBlocked);
            }
            if let Some((existing, pending)) = existing {
                reuse_requests.write(ReuseWarmSurface {
                    navigation: task.id,
                    existing,
                    pending,
                    next,
                    previous,
                });
            } else {
                attach_requests.write(AttachWarmSurface {
                    task_entity: entity,
                    stack: task.stack,
                    navigation: task.id,
                    task_url: task.url.clone(),
                    page_url: page.url,
                    next,
                    previous,
                });
            }
            commands.entity(entity).insert(PageOpenHandled);
        }
    }
}

fn reuse(
    mut requests: PopulatedMessageReader<ReuseWarmSurface>,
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
                .get_mut(request.existing)
                .ok()
                .map(|page_metadata| page_metadata.clone())
        };
        if let Ok(mut page_metadata) = metadata_q.get_mut(request.existing) {
            *page_metadata = request.next.clone();
        }
        if request.pending {
            if let Ok(mut handoff) = handoffs.get_mut(request.existing) {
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
            commands.entity(request.existing).insert(SurfaceHandoff {
                retain_visible: true,
                fallback,
                ..SurfaceHandoff::from((request.previous.clone(), request.navigation, 0, now))
            });
        }
        commands.entity(request.existing).remove::<(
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
            page: request.existing,
        });
    }
}

fn attach_or_spawn(
    mut requests: PopulatedMessageReader<AttachWarmSurface>,
    mut renderers: RendererPool,
    mut metadata_q: Query<&mut PageMetadata>,
    time: Res<Time>,
    mut commands: Commands,
) {
    let now = time.elapsed();
    for request in requests.read() {
        if let Some(spare) = renderers.take(request.page_url, request.task_entity) {
            if let Ok(mut page_metadata) = metadata_q.get_mut(spare) {
                *page_metadata = request.next.clone();
            }
            commands
                .entity(spare)
                .insert((
                    ChildOf(request.stack),
                    KeyboardOwner,
                    Visibility::Hidden,
                    SurfaceHandoff::from((request.previous.clone(), request.navigation, 0, now)),
                ))
                .remove::<(
                    SurfacePaintReady,
                    SurfacePresentationReady,
                    PageIdentity,
                    SurfaceBlocked,
                    BinIpcBlocked,
                    WarmPageSpare,
                    PrewarmedPage,
                )>();
            commands.trigger(vmux_ecs::UiPageReady { page: spare });
        } else {
            let webview = commands
                .spawn((
                    HostedPageBundle::from((
                        &request.task_url,
                        &request.next.title,
                        request.next.icon.clone(),
                    )),
                    SurfaceHandoff::from((request.previous.clone(), request.navigation, 0, now)),
                ))
                .id();
            commands.entity(webview).insert((
                ChildOf(request.stack),
                KeyboardOwner,
                Visibility::Hidden,
            ));
        }
    }
}
