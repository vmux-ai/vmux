use std::collections::HashSet;
use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ApplyDeferred;
use bevy_ecs::system::SystemParam;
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
use vmux_ecs::{PageIdentity, PageMetadata, PageOpenRequest, PageOpenSet, PageOpenTarget};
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
            .add_observer(cancel)
            .add_systems(First, retire_surfaces)
            .add_systems(
                Update,
                (ApplyDeferred, open)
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

type PendingPageOpen = (Without<PageOpenHandled>, Without<PageOpenError>);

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

#[derive(SystemParam)]
struct HostedPageWriter<'w, 's> {
    pages: Query<'w, 's, &'static HostedPage>,
    children: Query<'w, 's, &'static Children>,
    manifests: Query<'w, 's, &'static PageManifest>,
    hosted_pages: ParamSet<
        'w,
        's,
        (
            Query<
                'w,
                's,
                (&'static Surface, Has<SurfaceHandoff>),
                (With<Browser>, With<HostsPage>),
            >,
            Query<'w, 's, &'static mut PageMetadata>,
            Query<'w, 's, &'static mut SurfaceHandoff>,
        ),
    >,
    commands: Commands<'w, 's>,
}

impl HostedPageWriter<'_, '_> {
    fn page(&self, url: &str) -> Option<&HostedPage> {
        let mut selected = None;
        let mut score = (false, 0);
        for page in &self.pages {
            let Some(specificity) =
                vmux_api::RoutePattern::new(page.url, page.owns_subtree).specificity(url)
            else {
                continue;
            };
            if selected.is_none() || specificity >= score {
                selected = Some(page);
                score = specificity;
            }
        }
        selected
    }

    fn previous(&self, stack: Entity, except: Option<Entity>) -> Vec<Entity> {
        let Ok(children) = self.children.get(stack) else {
            return Vec::new();
        };
        children
            .iter()
            .filter(|&child| Some(child) != except)
            .collect()
    }

    fn reuse(
        &mut self,
        browser: Entity,
        pending: bool,
        task: &PageOpenTask,
        next: PageMetadata,
        now: Duration,
    ) {
        let previous = self.previous(task.stack, Some(browser));
        for surface in &previous {
            self.commands.entity(*surface).try_insert(SurfaceBlocked);
        }
        let fallback = if pending {
            None
        } else {
            self.hosted_pages
                .p1()
                .get_mut(browser)
                .ok()
                .map(|current| current.clone())
        };
        if let Ok(mut current) = self.hosted_pages.p1().get_mut(browser) {
            *current = next.clone();
        } else {
            self.commands.entity(browser).insert(next);
        }
        if pending {
            if let Ok(mut handoff) = self.hosted_pages.p2().get_mut(browser) {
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
            self.commands.entity(browser).insert(SurfaceHandoff {
                retain_visible: true,
                fallback,
                ..SurfaceHandoff::from((previous, task.id, 0, now))
            });
        }
        self.commands.entity(browser).remove::<(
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
            .trigger(vmux_ecs::UiPageReady { page: browser });
    }
}

fn open(
    tasks: Populated<(Entity, &PageOpenTask), PendingPageOpen>,
    navigations: Query<&PageNavigation>,
    histories: Query<(), With<HostHistory>>,
    mut writer: HostedPageWriter,
    time: Res<Time>,
) {
    let mut opened = HashSet::new();

    for (task_entity, task) in &tasks {
        if !navigations
            .get(task.stack)
            .is_ok_and(|navigation| navigation.0 == task.id)
        {
            continue;
        }
        let Some((page_url, owns_subtree, page_title)) = writer
            .page(&task.url)
            .map(|page| (page.url, page.owns_subtree, page.title))
        else {
            continue;
        };
        if !opened.insert(task.stack) {
            continue;
        }
        let next =
            PageManifestMetadata::from((writer.manifests.iter(), task.url.as_str(), page_title)).0;
        if !histories.contains(task.stack) {
            writer
                .commands
                .entity(task.stack)
                .insert(HostHistory::default());
        }
        let existing = {
            let hosted_browsers = writer.hosted_pages.p0();
            writer.children.get(task.stack).ok().and_then(|children| {
                children
                    .iter()
                    .filter_map(|child| {
                        let (surface, pending) = hosted_browsers.get(child).ok()?;
                        (vmux_api::RoutePattern::new(page_url, owns_subtree).matches(&surface.0)
                            || PagePlacement::reuses_urls(
                                writer.manifests.iter(),
                                &task.url,
                                &surface.0,
                            ))
                        .then_some((child, pending))
                    })
                    .max_by_key(|(_, pending)| *pending)
            })
        };
        if let Some((browser, pending)) = existing {
            writer.reuse(browser, pending, task, next, time.elapsed());
        } else {
            let previous = writer.previous(task.stack, None);
            for surface in &previous {
                writer.commands.entity(*surface).try_insert(SurfaceBlocked);
            }
            writer
                .commands
                .spawn((
                    HostedPageBundle::from((&task.url, &next.title, next.icon.clone())),
                    SurfaceHandoff::from((previous, task.id, 0, time.elapsed())),
                    ChildOf(task.stack),
                ))
                .insert(Visibility::Hidden);
        }
        writer.commands.entity(task_entity).insert(PageOpenHandled);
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
        if VmuxRoute::parse(&metadata.url).is_none()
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
