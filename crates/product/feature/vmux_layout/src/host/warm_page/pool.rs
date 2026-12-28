use std::collections::{HashMap, HashSet};
use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_time::Real;
use bevy_time::prelude::*;
use vmux_cef::prelude::{HostWindow, WebviewSet};
pub use vmux_contract::layout::surface::{RendererPool, WarmPageSpare};
use vmux_ecs::page::{PageManifest, PageManifestMetadata, PageReady, PrewarmPage};
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
use vmux_ecs::{CascadeRemovePlugin, PageOpenSet};
use vmux_flex::prelude::*;

use crate::cef::{HostedPageBundle, LayoutCef};
use crate::hosted_page::SurfaceHandoffFailed;
use crate::window::{FocusedWindow, VmuxWindow};

use super::PrewarmPageOpenSet;

pub(super) struct PoolPlugin;

struct PrewarmDelay;

impl Plugin for PoolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            DeadlinePlugin::<PrewarmDelay>::default(),
            CascadeRemovePlugin::<WarmPagePoolNode, Deadline<PrewarmDelay>>::default(),
        ))
        .add_systems(
            Update,
            reconcile
                .after(PageOpenSet::HandleKnownPages)
                .after(PrewarmPageOpenSet)
                .before(WebviewSet::CreateAndResize),
        );
    }
}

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
    manifests: Query<'w, 's, &'static PageManifest>,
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
    time: Res<'w, Time<Real>>,
    clock: Res<'w, Clock>,
    commands: Commands<'w, 's>,
}

impl PagePoolReconciler<'_, '_> {
    fn schedule_delay(&mut self, pool: Entity, after: Duration, now: Duration) {
        self.commands
            .entity(pool)
            .try_insert(Deadline::<PrewarmDelay>::after(
                &self.clock,
                after.saturating_sub(now),
            ));
    }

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
                        ..Default::default()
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
                retry.failures = retry.failures.saturating_add(1);
                let shift = retry.failures.saturating_sub(1).min(4);
                retry.after = Some(now + Duration::from_millis(100 * (1_u64 << shift)));
                self.commands.entity(entity).try_despawn();
                continue;
            }
            if ready && !failed {
                *retry = PoolRetry::default();
                self.commands
                    .entity(node)
                    .try_remove::<Deadline<PrewarmDelay>>();
            }
            if retained >= limit {
                self.commands.entity(entity).try_despawn();
            } else {
                retained += 1;
            }
        }
        if let Some(after) = retry.after.filter(|after| now < *after) {
            self.schedule_delay(node, after, now);
        } else if retained < limit && *remaining > 0 {
            *remaining -= 1;
            retry.after = None;
            self.commands
                .entity(node)
                .try_remove::<Deadline<PrewarmDelay>>();
            let page_metadata =
                PageManifestMetadata::from((self.manifests.iter(), page.url, page.title.as_str()))
                    .0;
            let webview = self
                .commands
                .spawn(HostedPageBundle::from((
                    page.url,
                    &page_metadata.title,
                    page_metadata.icon,
                )))
                .id();
            self.commands
                .entity(webview)
                .insert((WarmPageSpare { url: page.url }, ChildOf(node)));
        } else if retained < limit {
            self.schedule_delay(node, now + Duration::from_millis(16), now);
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
    let now = pool.time.elapsed();
    let retry_due = pool
        .pool_nodes
        .iter()
        .any(|(_, _, retry)| retry.after.is_some_and(|after| now >= after));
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
            pool.commands
                .entity(entity)
                .try_remove::<Deadline<PrewarmDelay>>();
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
