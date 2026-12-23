use std::collections::HashSet;
use std::time::Duration;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy_cef::prelude::BinIpcBlocked;
use vmux_ecs::page::{HostHistory, HostsPage, PageMetadataCatalog, PrewarmPage, PrewarmedPage};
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

#[derive(SystemParam)]
struct PreviousSurfaceLookup<'w, 's> {
    children: Query<'w, 's, &'static Children>,
}

impl PreviousSurfaceLookup<'_, '_> {
    fn block(&self, stack: Entity, except: Option<Entity>, commands: &mut Commands) -> Vec<Entity> {
        let previous = self
            .children
            .get(stack)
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
        previous
    }
}

#[derive(SystemParam)]
struct WarmPageOpener<'w, 's> {
    renderers: RendererPool<'w, 's>,
    hosted_pages: ParamSet<
        'w,
        's,
        (
            Query<
                'w,
                's,
                (Entity, &'static PageMetadata, Has<SurfaceHandoff>),
                (With<Browser>, With<HostsPage>),
            >,
            Query<'w, 's, &'static mut PageMetadata>,
            Query<'w, 's, &'static mut SurfaceHandoff>,
        ),
    >,
    commands: Commands<'w, 's>,
}

impl WarmPageOpener<'_, '_> {
    #[allow(clippy::too_many_arguments)]
    fn reuse(
        &mut self,
        task: &PageOpenTask,
        existing: Entity,
        pending: bool,
        next: PageMetadata,
        previous: Vec<Entity>,
        now: Duration,
    ) {
        let fallback = if pending {
            None
        } else {
            self.hosted_pages
                .p1()
                .get_mut(existing)
                .ok()
                .map(|page_metadata| page_metadata.clone())
        };
        if let Ok(mut page_metadata) = self.hosted_pages.p1().get_mut(existing) {
            *page_metadata = next;
        }
        if pending {
            if let Ok(mut handoff) = self.hosted_pages.p2().get_mut(existing) {
                for surface in previous {
                    if !handoff.previous.contains(&surface) {
                        handoff.previous.push(surface);
                    }
                }
                handoff.navigation = task.id;
                handoff.navigation_started = false;
                handoff.started_at = now;
            }
        } else {
            self.commands
                .entity(existing)
                .insert(SurfaceHandoff::retaining(previous, task.id, now).with_fallback(fallback));
        }
        self.commands.entity(existing).remove::<(
            SurfacePaintReady,
            SurfacePresentationReady,
            SurfaceTransitionReady,
            SurfaceHandoffFailed,
            PendingWebviewReveal,
            PageIdentity,
            SurfaceBlocked,
            BinIpcBlocked,
        )>();
        self.commands
            .trigger(vmux_ecs::UiPageReady { page: existing });
    }

    fn attach_or_spawn(
        &mut self,
        entity: Entity,
        task: &PageOpenTask,
        page: &PrewarmPage,
        next: PageMetadata,
        previous: Vec<Entity>,
        now: Duration,
    ) {
        if let Some(spare) = self.renderers.take(page.url, entity) {
            if let Ok(mut page_metadata) = self.hosted_pages.p1().get_mut(spare) {
                *page_metadata = next.clone();
            }
            self.commands
                .entity(spare)
                .insert((
                    ChildOf(task.stack),
                    KeyboardOwner,
                    Visibility::Hidden,
                    SurfaceHandoff::new(previous, task.id, 0, now),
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
            self.commands.trigger(vmux_ecs::UiPageReady { page: spare });
        } else {
            let webview = self
                .commands
                .spawn((
                    Browser::hosted_page_with_icon(&task.url, &next.title, next.icon.clone()),
                    SurfaceHandoff::new(previous, task.id, 0, now),
                ))
                .id();
            self.commands.entity(webview).insert((
                ChildOf(task.stack),
                KeyboardOwner,
                Visibility::Hidden,
            ));
        }
    }
}

fn open(
    pages: Query<&PrewarmPage>,
    metadata: PageMetadataCatalog,
    tasks: Query<(Entity, &PageOpenTask), PendingPageOpen>,
    navigations: Query<&PageNavigation>,
    histories: Query<(), With<HostHistory>>,
    previous_surfaces: PreviousSurfaceLookup,
    mut opener: WarmPageOpener,
    time: Res<Time>,
) {
    if tasks.is_empty() {
        return;
    }
    let pages = pages.iter().collect::<Vec<_>>();
    let mut handled_stacks = HashSet::new();

    for (entity, task) in &tasks {
        if !navigations
            .get(task.stack)
            .is_ok_and(|navigation| vmux_ecs::PageNavigationOps(*navigation).matches(task.id))
        {
            continue;
        }
        let Some(page) = pages
            .iter()
            .copied()
            .find(|page| vmux_ecs::page::PrewarmMatch::from((*page, task.url.as_str())).0)
        else {
            continue;
        };
        if handled_stacks.insert((task.stack, page.url)) {
            let next = metadata.metadata_for(&task.url, &page.title);
            let existing = {
                let hosted_browsers = opener.hosted_pages.p0();
                previous_surfaces
                    .children
                    .get(task.stack)
                    .ok()
                    .and_then(|children| {
                        children
                            .iter()
                            .filter_map(|child| {
                                let (_, current, pending) = hosted_browsers.get(child).ok()?;
                                vmux_ecs::page::PrewarmMatch::from((page, current.url.as_str()))
                                    .0
                                    .then_some((child, pending))
                            })
                            .max_by_key(|(_, pending)| *pending)
                    })
            };
            if !histories.contains(task.stack) {
                opener
                    .commands
                    .entity(task.stack)
                    .insert(HostHistory::default());
            }
            if let Some((existing, pending)) = existing {
                let previous =
                    previous_surfaces.block(task.stack, Some(existing), &mut opener.commands);
                opener.reuse(task, existing, pending, next, previous, time.elapsed());
                opener.commands.entity(entity).insert(PageOpenHandled);
                continue;
            }
            let previous = previous_surfaces.block(task.stack, None, &mut opener.commands);
            opener.attach_or_spawn(entity, task, page, next, previous, time.elapsed());
            opener.commands.entity(entity).insert(PageOpenHandled);
        }
    }
}
