use std::collections::{HashMap, HashSet};
use std::time::Duration;

use bevy::ecs::lifecycle::Remove;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::time::Real;
use bevy_cef::prelude::{CefSystems, HostWindow};
use vmux_ecs::page::{PageMetadataCatalog, PageReady, PrewarmPage, PrewarmedPage};
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
use vmux_ecs::{PageIdentity, PageNavigation, PageOpenSet, PageOpenTask};
use vmux_flex::prelude::*;

use crate::cef::{Browser, LayoutCef};
use crate::hosted_page::{
    SurfaceHandoffFailed, SurfacePaintReady, SurfacePresentationReady, SurfaceTransitionReady,
};
use crate::window::{FocusedWindow, VmuxWindow, WindowHierarchy};

use super::PrewarmPageOpenSet;

pub(super) struct PoolPlugin;

struct PrewarmDelay;

impl Plugin for PoolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(DeadlinePlugin::<PrewarmDelay>::default())
            .add_observer(cancel)
            .add_systems(
                Update,
                reconcile
                    .after(PageOpenSet::HandleKnownPages)
                    .after(PrewarmPageOpenSet)
                    .before(CefSystems::CreateAndResize),
            );
    }
}

#[derive(Component)]
#[require(PrewarmedPage, Reservation)]
pub struct WarmPageSpare {
    pub(super) url: &'static str,
}

#[derive(SystemParam)]
pub struct RendererPool<'w, 's> {
    spares: Query<
        'w,
        's,
        (Entity, &'static WarmPageSpare, &'static mut Reservation),
        (With<PageReady>, Without<SurfaceHandoffFailed>),
    >,
    windows: WindowHierarchy<'w, 's>,
    requests: Query<'w, 's, &'static PageOpenTask>,
    navigations: Query<'w, 's, &'static PageNavigation>,
    commands: Commands<'w, 's>,
}

impl RendererPool<'_, '_> {
    pub fn take(&mut self, url: &str, request: Entity) -> Option<Entity> {
        let task = self.requests.get(request).ok()?;
        if !self
            .navigations
            .get(task.stack)
            .is_ok_and(|navigation| vmux_ecs::PageNavigationOps(*navigation).matches(task.id))
        {
            return None;
        }
        let window = self.windows.get(task.stack);
        for (entity, spare, mut reservation) in &mut self.spares {
            if spare.url != url || reservation.0.is_some() || self.windows.get(entity) != window {
                continue;
            }
            reservation.0 = Some(request);
            self.commands.entity(entity).remove::<(
                WarmPageSpare,
                Reservation,
                PrewarmedPage,
                SurfacePaintReady,
                SurfacePresentationReady,
                SurfaceTransitionReady,
                PageIdentity,
            )>();
            return Some(entity);
        }
        None
    }
}

#[derive(Component, Default)]
struct Reservation(Option<Entity>);

#[derive(Component)]
#[require(PoolRetry)]
pub(super) struct WarmPagePoolNode {
    url: &'static str,
}

#[derive(Component, Default)]
struct PoolRetry {
    failures: u32,
    after: Option<Duration>,
}

struct PoolRetryOps<'a>(&'a PoolRetry);

impl PoolRetryOps<'_> {
    fn waiting(&self, now: Duration) -> Option<Duration> {
        let after = self.0.after?;
        (now < after).then_some(after)
    }

    fn due(&self, now: Duration) -> bool {
        self.0.after.is_some_and(|after| now >= after)
    }
}

struct PoolRetryMut<'a>(&'a mut PoolRetry);

impl PoolRetryMut<'_> {
    fn failed(&mut self, now: Duration) {
        self.0.failures = self.0.failures.saturating_add(1);
        let shift = self.0.failures.saturating_sub(1).min(4);
        self.0.after = Some(now + Duration::from_millis(100 * (1_u64 << shift)));
    }

    fn succeeded(&mut self) {
        *self.0 = PoolRetry::default();
    }

    fn dispatched(&mut self) {
        self.0.after = None;
    }
}

#[derive(SystemParam)]
struct PoolWake<'w> {
    time: Res<'w, Time<Real>>,
    clock: Res<'w, Clock>,
}

impl PoolWake<'_> {
    fn now(&self) -> Duration {
        self.time.elapsed()
    }

    fn schedule(&self, commands: &mut Commands, pool: Entity, after: Duration, now: Duration) {
        commands
            .entity(pool)
            .try_insert(Deadline::<PrewarmDelay>::after(
                &self.clock,
                after.saturating_sub(now),
            ));
    }

    fn cancel(&self, commands: &mut Commands, pool: Entity) {
        commands.entity(pool).try_remove::<Deadline<PrewarmDelay>>();
    }
}

fn cancel(removed: On<Remove<WarmPagePoolNode>>, mut commands: Commands) {
    commands
        .entity(removed.entity)
        .try_remove::<Deadline<PrewarmDelay>>();
}

#[derive(SystemParam)]
struct WarmPagePoolChanges<'w, 's> {
    changed_pages: Query<'w, 's, (), Or<(Added<PrewarmPage>, Changed<PrewarmPage>)>>,
    removed_pages: RemovedComponents<'w, 's, PrewarmPage>,
    changed_pool_nodes: Query<'w, 's, (), Added<WarmPagePoolNode>>,
    changed_windows: Query<'w, 's, (), Added<VmuxWindow>>,
    changed_layout_ready: Query<'w, 's, (), (With<LayoutCef>, Added<PageReady>)>,
    changed_spares: Query<'w, 's, (), Added<WarmPageSpare>>,
    changed_ready: Query<'w, 's, (), (With<WarmPageSpare>, Added<PageReady>)>,
    changed_failures: Query<'w, 's, (), (With<WarmPageSpare>, Added<SurfaceHandoffFailed>)>,
    removed_spares: RemovedComponents<'w, 's, WarmPageSpare>,
    removed_pools: RemovedComponents<'w, 's, WarmPagePoolNode>,
    expired_delays: RemovedComponents<'w, 's, Deadline<PrewarmDelay>>,
}

impl WarmPagePoolChanges<'_, '_> {
    fn dirty(&mut self, retry_due: bool) -> bool {
        let page_removed = self.removed_pages.read().count() > 0;
        let spare_removed = self.removed_spares.read().count() > 0;
        let pool_removed = self.removed_pools.read().count() > 0;
        let delay_expired = self.expired_delays.read().count() > 0;
        !self.changed_pages.is_empty()
            || !self.changed_pool_nodes.is_empty()
            || !self.changed_windows.is_empty()
            || !self.changed_layout_ready.is_empty()
            || !self.changed_spares.is_empty()
            || !self.changed_ready.is_empty()
            || !self.changed_failures.is_empty()
            || retry_due
            || page_removed
            || spare_removed
            || pool_removed
            || delay_expired
    }
}

#[derive(SystemParam)]
struct PagePoolReconciler<'w, 's> {
    metadata: PageMetadataCatalog<'w, 's>,
    pool_nodes: Query<'w, 's, (Entity, &'static WarmPagePoolNode, &'static mut PoolRetry)>,
    spares: Query<
        'w,
        's,
        (
            Entity,
            &'static WarmPageSpare,
            Has<SurfaceHandoffFailed>,
            Has<PageReady>,
        ),
    >,
    wake: PoolWake<'w>,
    commands: Commands<'w, 's>,
}

impl PagePoolReconciler<'_, '_> {
    fn reconcile_page(
        &mut self,
        page: &PrewarmPage,
        limit: usize,
        window: Entity,
        now: Duration,
        remaining: &mut usize,
    ) {
        let mut existing = self
            .pool_nodes
            .iter_mut()
            .find(|(_, node, _)| node.url == page.url);
        let fresh = existing.is_none();
        let node = match existing.as_ref() {
            Some((entity, _, _)) => *entity,
            None => self
                .commands
                .spawn((
                    WarmPagePoolNode { url: page.url },
                    Node {
                        width: Val::Px(0.0),
                        height: Val::Px(0.0),
                        position_type: PositionType::Absolute,
                        ..default()
                    },
                    Visibility::Hidden,
                    ChildOf(window),
                ))
                .id(),
        };
        let mut initial = PoolRetry::default();
        let retry = match existing.as_mut() {
            Some((_, _, retry)) => &mut **retry,
            None => &mut initial,
        };
        let failed = self
            .spares
            .iter()
            .any(|(_, spare, failed, _)| spare.url == page.url && failed);
        let mut retained = 0;
        for (entity, spare, failure, ready) in &self.spares {
            if spare.url != page.url {
                continue;
            }
            if failure {
                PoolRetryMut(retry).failed(now);
                self.commands.entity(entity).try_despawn();
                continue;
            }
            if ready && !failed {
                PoolRetryMut(retry).succeeded();
                self.wake.cancel(&mut self.commands, node);
            }
            if retained >= limit {
                self.commands.entity(entity).try_despawn();
            } else {
                retained += 1;
            }
        }
        if let Some(after) = PoolRetryOps(retry).waiting(now) {
            self.wake.schedule(&mut self.commands, node, after, now);
        } else if retained < limit && *remaining > 0 {
            *remaining -= 1;
            PoolRetryMut(retry).dispatched();
            self.wake.cancel(&mut self.commands, node);
            let page_metadata = self.metadata.metadata_for(page.url, &page.title);
            let webview = self
                .commands
                .spawn(Browser::hosted_page_with_icon(
                    page.url,
                    &page_metadata.title,
                    page_metadata.icon,
                ))
                .id();
            self.commands
                .entity(webview)
                .insert((WarmPageSpare { url: page.url }, ChildOf(node)));
        } else if retained < limit {
            self.wake.schedule(
                &mut self.commands,
                node,
                now + Duration::from_millis(16),
                now,
            );
        }
        if fresh {
            self.commands.entity(node).insert(initial);
        }
    }
}

fn reconcile(
    pages: Query<&PrewarmPage>,
    vmux_windows: Query<(Entity, &HostWindow), With<VmuxWindow>>,
    focused_window: FocusedWindow,
    layout_ready: Query<(), (With<LayoutCef>, With<PageReady>)>,
    mut pool: PagePoolReconciler,
    mut changes: WarmPagePoolChanges,
) {
    let now = pool.wake.now();
    let retry_due = pool
        .pool_nodes
        .iter()
        .any(|(_, _, retry)| PoolRetryOps(retry).due(now));
    if !changes.dirty(retry_due) || layout_ready.is_empty() {
        return;
    }
    let Some(window) = focused_window
        .entity()
        .and_then(|focused| {
            vmux_windows
                .iter()
                .find_map(|(root, host)| (host.0 == focused).then_some(root))
        })
        .or_else(|| vmux_windows.iter().next().map(|(root, _)| root))
    else {
        return;
    };
    let mut desired = HashMap::new();
    for page in &pages {
        if page.pool_size > 0 && !page.url.is_empty() {
            desired.insert(page.url, page.pool_size);
        }
    }
    for (entity, node, _) in &pool.pool_nodes {
        if !desired.contains_key(node.url) {
            pool.wake.cancel(&mut pool.commands, entity);
            pool.commands.entity(entity).try_despawn();
        }
    }
    for (entity, spare, _, _) in &pool.spares {
        if !desired.contains_key(spare.url) {
            pool.commands.entity(entity).try_despawn();
        }
    }
    let mut processed = HashSet::new();
    let mut remaining = 1;
    for page in &pages {
        let Some(&limit) = desired.get(page.url) else {
            continue;
        };
        if !processed.insert(page.url) {
            continue;
        }
        pool.reconcile_page(page, limit, window, now, &mut remaining);
    }
}
