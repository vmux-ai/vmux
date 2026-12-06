use std::collections::HashSet;
use std::time::Duration;

use bevy::prelude::*;
use bevy_cef::prelude::{BinIpcBlocked, UiInput};
use vmux_ecs::page::{
    HostHistory, HostsPage, PageMetadataCatalog, PageReady, PrewarmPage, PrewarmedPage,
};
use vmux_ecs::{
    KeyboardOwner, PageIdentity, PageMetadata, PageNavigation, PageOpenError, PageOpenHandled,
    PageOpenSet, PageOpenTask,
};
use vmux_flex::prelude::*;

use crate::PendingWebviewReveal;
use crate::cef::Browser;
use crate::hosted_page::{
    SurfaceBlocked, SurfaceHandoff, SurfaceHandoffFailed, SurfacePaintReady,
    SurfacePresentationReady, SurfaceTransitionReady,
};

use super::PrewarmPageOpenSet;
use super::pool::{RendererPool, WarmPageSpare};

pub(super) struct OpenPlugin;

impl Plugin for OpenPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            open.in_set(PageOpenSet::HandleKnownPages)
                .in_set(PrewarmPageOpenSet),
        );
    }
}

type PendingPageOpen = (Without<PageOpenHandled>, Without<PageOpenError>);

fn open(
    pages: Query<&PrewarmPage>,
    metadata: PageMetadataCatalog,
    tasks: Query<(Entity, &PageOpenTask), PendingPageOpen>,
    navigations: Query<&PageNavigation>,
    histories: Query<(), With<HostHistory>>,
    mut renderers: RendererPool,
    children: Query<&Children>,
    mut hosted_pages: ParamSet<(
        Query<
            (Entity, &'static PageMetadata, Has<SurfaceHandoff>),
            (With<Browser>, With<HostsPage>),
        >,
        Query<&'static mut PageMetadata>,
        Query<&'static mut SurfaceHandoff>,
    )>,
    time: Res<Time>,
    mut commands: Commands,
) {
    if tasks.is_empty() {
        return;
    }
    let pages = pages.iter().collect::<Vec<_>>();
    let mut handled_stacks = HashSet::new();

    for (entity, task) in &tasks {
        if !navigations
            .get(task.stack)
            .is_ok_and(|navigation| navigation.matches(task.id))
        {
            continue;
        }
        let Some(page) = pages
            .iter()
            .copied()
            .find(|page| page.answers_for(&task.url))
        else {
            continue;
        };
        if handled_stacks.insert((task.stack, page.url)) {
            let next = metadata.metadata_for(&task.url, &page.title);
            let existing = {
                let hosted_browsers = hosted_pages.p0();
                children.get(task.stack).ok().and_then(|children| {
                    children
                        .iter()
                        .filter_map(|child| {
                            let (_, current, pending) = hosted_browsers.get(child).ok()?;
                            page.reuses(&current.url).then_some((child, pending))
                        })
                        .max_by_key(|(_, pending)| *pending)
                })
            };
            if !histories.contains(task.stack) {
                commands.entity(task.stack).insert(HostHistory::default());
            }
            if let Some((existing, pending)) = existing {
                reuse_existing_surface(
                    entity,
                    task,
                    existing,
                    pending,
                    next,
                    &children,
                    &mut hosted_pages,
                    time.elapsed(),
                    &mut commands,
                );
                continue;
            }
            attach_spare_or_spawn(
                entity,
                task,
                page,
                next,
                &mut renderers,
                &children,
                &mut hosted_pages,
                time.elapsed(),
                &mut commands,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn reuse_existing_surface(
    entity: Entity,
    task: &PageOpenTask,
    existing: Entity,
    pending: bool,
    next: PageMetadata,
    children: &Query<&Children>,
    hosted_pages: &mut ParamSet<(
        Query<
            (Entity, &'static PageMetadata, Has<SurfaceHandoff>),
            (With<Browser>, With<HostsPage>),
        >,
        Query<&'static mut PageMetadata>,
        Query<&'static mut SurfaceHandoff>,
    )>,
    now: Duration,
    commands: &mut Commands,
) {
    let previous = children
        .get(task.stack)
        .map(|children| {
            children
                .iter()
                .filter(|child| *child != existing)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    for surface in &previous {
        commands.entity(*surface).try_insert(SurfaceBlocked);
    }
    let fallback = if pending {
        None
    } else {
        hosted_pages
            .p1()
            .get_mut(existing)
            .ok()
            .map(|page_metadata| page_metadata.clone())
    };
    if let Ok(mut page_metadata) = hosted_pages.p1().get_mut(existing) {
        *page_metadata = next;
    }
    if pending {
        if let Ok(mut handoff) = hosted_pages.p2().get_mut(existing) {
            handoff.retarget(task.id, now);
        }
    } else {
        commands
            .entity(existing)
            .insert(SurfaceHandoff::retaining(previous, task.id, now).with_fallback(fallback));
    }
    commands
        .entity(existing)
        .remove::<SurfacePaintReady>()
        .remove::<SurfacePresentationReady>()
        .remove::<SurfaceTransitionReady>()
        .remove::<SurfaceHandoffFailed>()
        .remove::<PendingWebviewReveal>()
        .remove::<PageIdentity>()
        .remove::<(SurfaceBlocked, BinIpcBlocked)>();
    commands.trigger(UiInput {
        webview: existing,
        payload: PageReady {},
    });
    commands.entity(entity).insert(PageOpenHandled);
}

#[allow(clippy::too_many_arguments)]
fn attach_spare_or_spawn(
    entity: Entity,
    task: &PageOpenTask,
    page: &PrewarmPage,
    next: PageMetadata,
    renderers: &mut RendererPool,
    children: &Query<&Children>,
    hosted_pages: &mut ParamSet<(
        Query<
            (Entity, &'static PageMetadata, Has<SurfaceHandoff>),
            (With<Browser>, With<HostsPage>),
        >,
        Query<&'static mut PageMetadata>,
        Query<&'static mut SurfaceHandoff>,
    )>,
    now: Duration,
    commands: &mut Commands,
) {
    let previous = children
        .get(task.stack)
        .map(|children| children.iter().collect::<Vec<_>>())
        .unwrap_or_default();
    for surface in &previous {
        commands.entity(*surface).try_insert(SurfaceBlocked);
    }
    if let Some(spare) = renderers.take(page.url, entity) {
        if let Ok(mut page_metadata) = hosted_pages.p1().get_mut(spare) {
            *page_metadata = next.clone();
        }
        commands
            .entity(spare)
            .insert((
                ChildOf(task.stack),
                KeyboardOwner,
                Visibility::Hidden,
                SurfaceHandoff::new(previous, task.id, 0, now),
            ))
            .remove::<SurfacePaintReady>()
            .remove::<SurfacePresentationReady>()
            .remove::<PageIdentity>()
            .remove::<(SurfaceBlocked, BinIpcBlocked)>()
            .remove::<(WarmPageSpare, PrewarmedPage)>();
        commands.trigger(UiInput {
            webview: spare,
            payload: PageReady {},
        });
    } else {
        let webview = commands
            .spawn((
                Browser::hosted_page_with_icon(&task.url, &next.title, next.icon.clone()),
                SurfaceHandoff::new(previous, task.id, 0, now),
            ))
            .id();
        commands
            .entity(webview)
            .insert((ChildOf(task.stack), KeyboardOwner, Visibility::Hidden));
    }
    commands.entity(entity).insert(PageOpenHandled);
}
