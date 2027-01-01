use std::collections::{HashMap, HashSet};
use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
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

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum PoolPhase {
    Detect,
    Reconcile,
}

impl Plugin for PoolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            DeadlinePlugin::<PrewarmDelay>::default(),
            CascadeRemovePlugin::<WarmPagePoolNode, Deadline<PrewarmDelay>>::default(),
        ))
        .add_message::<PoolDirty>()
        .add_message::<PoolTime>()
        .add_message::<ReconcileWindow>()
        .configure_sets(
            Update,
            (PoolPhase::Detect, PoolPhase::Reconcile)
                .chain()
                .after(PageOpenSet::HandleKnownPages)
                .after(PrewarmPageOpenSet)
                .before(WebviewSet::CreateAndResize),
        )
        .add_systems(
            Update,
            (detect_changes, detect_removals, detect_retry)
                .in_set(PoolPhase::Detect)
                .run_if(is_ready),
        )
        .add_systems(
            Update,
            (prune, reconcile)
                .chain()
                .in_set(PoolPhase::Reconcile)
                .run_if(is_ready)
                .run_if(on_message::<PoolDirty>),
        );
    }
}

#[derive(Message, Clone, Copy)]
struct PoolDirty;

#[derive(Message, Clone, Copy)]
struct PoolTime(Duration);

#[derive(Message, Clone, Copy)]
struct ReconcileWindow {
    window: Entity,
    now: Duration,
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

fn is_ready(layout_ready: Query<(), (With<LayoutCef>, With<PageReady>)>) -> bool {
    !layout_ready.is_empty()
}

fn detect_retry(
    pool_nodes: Query<&PoolRetry, With<WarmPagePoolNode>>,
    time: Res<Time<Real>>,
    mut times: MessageWriter<PoolTime>,
    mut dirty: MessageWriter<PoolDirty>,
) {
    let now = time.elapsed();
    times.write(PoolTime(now));
    if pool_nodes
        .iter()
        .any(|retry| retry.after.is_some_and(|after| now >= after))
    {
        dirty.write(PoolDirty);
    }
}

fn detect_changes(
    changed_pages: Query<(), Or<(Added<PrewarmPage>, Changed<PrewarmPage>)>>,
    changed_pool_nodes: Query<(), Added<WarmPagePoolNode>>,
    changed_windows: Query<(), Added<VmuxWindow>>,
    changed_layout_ready: Query<(), (With<LayoutCef>, Added<PageReady>)>,
    changed_spares: Query<(), Added<WarmPageSpare>>,
    changed_ready: Query<(), (With<WarmPageSpare>, Added<PageReady>)>,
    changed_failures: Query<(), (With<WarmPageSpare>, Added<SurfaceHandoffFailed>)>,
    mut dirty: MessageWriter<PoolDirty>,
) {
    if !changed_pages.is_empty()
        || !changed_pool_nodes.is_empty()
        || !changed_windows.is_empty()
        || !changed_layout_ready.is_empty()
        || !changed_spares.is_empty()
        || !changed_ready.is_empty()
        || !changed_failures.is_empty()
    {
        dirty.write(PoolDirty);
    }
}

fn detect_removals(
    mut removed_pages: RemovedComponents<PrewarmPage>,
    mut removed_spares: RemovedComponents<WarmPageSpare>,
    mut removed_pools: RemovedComponents<WarmPagePoolNode>,
    mut expired_delays: RemovedComponents<Deadline<PrewarmDelay>>,
    mut dirty: MessageWriter<PoolDirty>,
) {
    let page_removed = removed_pages.read().count() > 0;
    let spare_removed = removed_spares.read().count() > 0;
    let pool_removed = removed_pools.read().count() > 0;
    let delay_expired = expired_delays.read().count() > 0;
    if page_removed || spare_removed || pool_removed || delay_expired {
        dirty.write(PoolDirty);
    }
}

fn prune(
    pages: Query<&PrewarmPage>,
    vmux_windows: Query<(Entity, &HostWindow), With<VmuxWindow>>,
    focused_window: FocusedWindow,
    pool_nodes: Query<(Entity, &WarmPagePoolNode)>,
    spares: Query<(Entity, &WarmPageSpare)>,
    mut times: MessageReader<PoolTime>,
    mut target_window: MessageWriter<ReconcileWindow>,
    mut commands: Commands,
) {
    let Some(now) = times.read().last().map(|sample| sample.0) else {
        return;
    };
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
    for (entity, node) in &pool_nodes {
        if !desired.contains_key(node.url) {
            commands
                .entity(entity)
                .try_remove::<Deadline<PrewarmDelay>>();
            commands.entity(entity).try_despawn();
        }
    }
    for (entity, spare) in &spares {
        if !desired.contains_key(spare.url) {
            commands.entity(entity).try_despawn();
        }
    }
    target_window.write(ReconcileWindow { window, now });
}

fn reconcile(
    mut target_window: PopulatedMessageReader<ReconcileWindow>,
    pages: Query<&PrewarmPage>,
    manifests: Query<&PageManifest>,
    mut pool_nodes: Query<(Entity, &WarmPagePoolNode, &mut PoolRetry)>,
    spares: Query<(
        Entity,
        &WarmPageSpare,
        Has<SurfaceHandoffFailed>,
        Has<PageReady>,
    )>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let Some(ReconcileWindow { window, now }) = target_window.read().last().copied() else {
        return;
    };
    let mut processed = HashSet::new();
    let mut remaining = 1usize;
    for page in &pages {
        if page.pool_size == 0 || page.url.is_empty() || !processed.insert(page.url) {
            continue;
        }
        let limit = page.pool_size;
        let mut existing = pool_nodes
            .iter_mut()
            .find(|(_, node, _)| node.url == page.url);
        let fresh = existing.is_none();
        let node = match existing.as_ref() {
            Some((entity, _, _)) => *entity,
            None => commands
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
        let failed = spares
            .iter()
            .any(|(_, spare, failed, _)| spare.url == page.url && failed);
        let mut retained = 0;
        for (entity, spare, failure, ready) in &spares {
            if spare.url != page.url {
                continue;
            }
            if failure {
                retry.failures = retry.failures.saturating_add(1);
                let shift = retry.failures.saturating_sub(1).min(4);
                retry.after = Some(now + Duration::from_millis(100 * (1_u64 << shift)));
                commands.entity(entity).try_despawn();
                continue;
            }
            if ready && !failed {
                *retry = PoolRetry::default();
                commands.entity(node).try_remove::<Deadline<PrewarmDelay>>();
            }
            if retained >= limit {
                commands.entity(entity).try_despawn();
            } else {
                retained += 1;
            }
        }
        if let Some(after) = retry.after.filter(|after| now < *after) {
            commands
                .entity(node)
                .try_insert(Deadline::<PrewarmDelay>::from((
                    &*clock,
                    after.saturating_sub(now),
                )));
        } else if retained < limit && remaining > 0 {
            remaining -= 1;
            retry.after = None;
            commands.entity(node).try_remove::<Deadline<PrewarmDelay>>();
            let page_metadata =
                PageManifestMetadata::from((manifests.iter(), page.url, page.title.as_str())).0;
            let webview = commands
                .spawn(HostedPageBundle::from((
                    page.url,
                    &page_metadata.title,
                    page_metadata.icon,
                )))
                .id();
            commands
                .entity(webview)
                .insert((WarmPageSpare { url: page.url }, ChildOf(node)));
        } else if retained < limit {
            commands
                .entity(node)
                .try_insert(Deadline::<PrewarmDelay>::from((
                    &*clock,
                    Duration::from_millis(16),
                )));
        }
        if fresh {
            commands.entity(node).insert(initial);
        }
    }
}
