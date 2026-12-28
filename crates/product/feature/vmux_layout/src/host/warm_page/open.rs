use std::collections::HashSet;
use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_time::prelude::*;
use vmux_cef::prelude::BinIpcBlocked;
use vmux_contract::{PageNavigation, PageOpenError, PageOpenHandled, PageOpenTask};
use vmux_ecs::page::{
    HostHistory, HostsPage, PageManifest, PageManifestMetadata, PrewarmPage, PrewarmedPage,
};
use vmux_ecs::{KeyboardOwner, PageIdentity, PageMetadata, PageOpenSet};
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
        app.configure_sets(
            Update,
            PrewarmPageOpenSet.in_set(vmux_ecs::LayoutSet::PrewarmPageOpen),
        )
        .add_systems(
            Update,
            open.in_set(PageOpenSet::HandleKnownPages)
                .in_set(PrewarmPageOpenSet),
        );
    }
}

type PendingPageOpen = (Without<PageOpenHandled>, Without<PageOpenError>);

#[derive(SystemParam)]
struct WarmPageOpener<'w, 's> {
    renderers: RendererPool<'w, 's>,
    children: Query<'w, 's, &'static Children>,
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
            self.commands.entity(existing).insert(SurfaceHandoff {
                retain_visible: true,
                fallback,
                ..SurfaceHandoff::from((previous, task.id, 0, now))
            });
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
                    SurfaceHandoff::from((previous, task.id, 0, now)),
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
                    HostedPageBundle::from((&task.url, &next.title, next.icon.clone())),
                    SurfaceHandoff::from((previous, task.id, 0, now)),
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
    pages: Populated<&PrewarmPage>,
    manifests: Query<&PageManifest>,
    tasks: Populated<(Entity, &PageOpenTask), PendingPageOpen>,
    navigations: Query<&PageNavigation>,
    histories: Query<(), With<HostHistory>>,
    mut opener: WarmPageOpener,
    time: Res<Time>,
) {
    let pages = pages.iter().collect::<Vec<_>>();
    let mut handled_stacks = HashSet::new();

    for (entity, task) in &tasks {
        if !navigations
            .get(task.stack)
            .is_ok_and(|navigation| navigation.0 == task.id)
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
            let next = PageManifestMetadata::from((
                manifests.iter(),
                task.url.as_str(),
                page.title.as_str(),
            ))
            .0;
            let existing = {
                let hosted_browsers = opener.hosted_pages.p0();
                opener.children.get(task.stack).ok().and_then(|children| {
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
            let except = existing.map(|(surface, _)| surface);
            let previous = opener
                .children
                .get(task.stack)
                .map(|children| {
                    children
                        .iter()
                        .filter(|child| Some(*child) != except)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            for surface in &previous {
                opener.commands.entity(*surface).try_insert(SurfaceBlocked);
            }
            if let Some((existing, pending)) = existing {
                opener.reuse(task, existing, pending, next, previous, time.elapsed());
                opener.commands.entity(entity).insert(PageOpenHandled);
                continue;
            }
            opener.attach_or_spawn(entity, task, page, next, previous, time.elapsed());
            opener.commands.entity(entity).insert(PageOpenHandled);
        }
    }
}
