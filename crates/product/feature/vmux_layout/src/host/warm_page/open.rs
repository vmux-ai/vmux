use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_time::prelude::*;
use vmux_cef::prelude::BinIpcBlocked;
use vmux_contract::{PageOpenError, PageOpenHandled, PageOpenTask};
use vmux_ecs::page::{HostsPage, PrewarmPage, PrewarmedPage};
use vmux_ecs::{KeyboardOwner, PageIdentity, PageMetadata};
use vmux_flex::prelude::*;

use crate::PendingWebviewReveal;
use crate::cef::{Browser, HostedPageBundle};
use crate::hosted_page::{
    SurfaceBlocked, SurfaceHandoff, SurfaceHandoffFailed, SurfacePaintReady,
    SurfacePresentationReady, SurfaceTransitionReady,
};

use super::pool::{RendererPool, WarmPageSpare};

pub(super) type PendingPageOpen = (Without<PageOpenHandled>, Without<PageOpenError>);

#[derive(SystemParam)]
pub(super) struct WarmPageOpener<'w, 's> {
    renderers: RendererPool<'w, 's>,
    pub(super) children: Query<'w, 's, &'static Children>,
    pub(super) hosted_pages: ParamSet<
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
    pub(super) commands: Commands<'w, 's>,
    time: Res<'w, Time>,
}

impl WarmPageOpener<'_, '_> {
    pub(super) fn reuse(
        &mut self,
        task: &PageOpenTask,
        existing: Entity,
        pending: bool,
        next: PageMetadata,
        previous: Vec<Entity>,
    ) {
        let now = self.time.elapsed();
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

    pub(super) fn attach_or_spawn(
        &mut self,
        entity: Entity,
        task: &PageOpenTask,
        page: &PrewarmPage,
        next: PageMetadata,
        previous: Vec<Entity>,
    ) {
        let now = self.time.elapsed();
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
