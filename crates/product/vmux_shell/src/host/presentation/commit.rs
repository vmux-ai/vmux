use std::collections::{HashMap, HashSet};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ApplyDeferred;
pub use vmux_contract::layout::{NativeSelectionCommitted, NativeSurfaceReused};
use vmux_ecs::LastActivatedAt;
pub use vmux_ecs::NativePresentationSet;
use vmux_ecs::page::{HostsPage, PageReady};
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, DeadlineSet, Instant, TimeWake};
use vmux_ecs::{Active, CascadeRemovePlugin, PagePresented, PageTransition};
use vmux_flex::prelude::*;

use crate::PendingWebviewReveal;
use crate::cef::Browser;
use crate::hosted_page::{
    HandoffCommitSet, SurfaceBlocked, SurfaceHandoff, SurfacePresentationReady,
};
use crate::page_slot::{Current as SlotCurrent, PageSlotSet, Transition as SlotTransition};
use crate::pane::{Pane, PaneSplit};
use crate::stack::Stack;
use crate::tab::Tab;

use super::readiness::{DescendantReadiness, NativeReuseReadiness, ReadinessPlugin};
use super::transition::{
    CommitTransitionBatch, Layer, Retiring, TimeoutDisposition, Transition, TransitionPlugin,
    TransitionRollback,
};

pub(super) struct CommitPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PresentationSettleSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PresentationFlushSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct ExpireSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum PresentationSettlePhase {
    Detect,
    Readiness,
    Settle,
    Commit,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum NativeSettlePhase {
    Check,
    Commit,
    Project,
}

#[derive(Message, Clone, Copy)]
pub(super) struct PresentationDirty;

struct PresentationTimeout;

impl Plugin for CommitPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            DeadlinePlugin::<PresentationTimeout>::default(),
            CascadeRemovePlugin::<Transition, Deadline<PresentationTimeout>>::default(),
            ReadinessPlugin,
            TransitionPlugin,
        ))
        .add_message::<NativeSurfaceReused>()
        .add_message::<NativeSelectionCommitted>()
        .add_message::<PresentationDirty>()
        .configure_sets(First, ExpireSet.after(DeadlineSet::Fire))
        .configure_sets(
            PostUpdate,
            (
                NativePresentationSet::Place,
                NativePresentationSet::Settle,
                NativePresentationSet::Sync,
                NativePresentationSet::Finalize,
            )
                .chain(),
        )
        .configure_sets(
            PostUpdate,
            (
                PresentationSettlePhase::Detect,
                PresentationSettlePhase::Readiness,
                PresentationSettlePhase::Settle,
                PresentationSettlePhase::Commit,
            )
                .chain()
                .in_set(PresentationSettleSet)
                .after(PageSlotSet)
                .after(HandoffCommitSet),
        )
        .configure_sets(
            PostUpdate,
            (
                NativeSettlePhase::Check,
                NativeSettlePhase::Commit,
                NativeSettlePhase::Project,
            )
                .chain()
                .in_set(NativePresentationSet::Settle)
                .run_if(on_message::<NativeSurfaceReused>),
        )
        .add_observer(wake)
        .add_systems(First, expire.in_set(ExpireSet))
        .add_systems(Update, schedule_deadline_wake)
        .add_systems(
            PostUpdate,
            (
                detect_changes,
                detect_state_removals,
                detect_surface_removals,
            )
                .in_set(PresentationSettlePhase::Detect),
        )
        .add_systems(
            PostUpdate,
            settle
                .in_set(PresentationSettlePhase::Settle)
                .run_if(on_message::<PresentationDirty>),
        )
        .add_systems(
            PostUpdate,
            ApplyDeferred
                .in_set(PresentationFlushSet)
                .after(PresentationSettleSet),
        )
        .add_systems(
            PostUpdate,
            visibility
                .after(PresentationFlushSet)
                .before(LayoutSystems::Layout)
                .run_if(projection_changed),
        )
        .add_systems(
            PostUpdate,
            (settle_native, ApplyDeferred)
                .chain()
                .in_set(NativeSettlePhase::Commit),
        )
        .add_systems(
            PostUpdate,
            (visibility, ApplyDeferred)
                .chain()
                .in_set(NativeSettlePhase::Project),
        );
    }
}

fn wake(_: On<Add<Transition>>, If(wake): If<Res<TimeWake>>) {
    wake.0.wake_by_ref();
}

fn expire(
    pending: Populated<(Entity, &Transition)>,
    clock: Option<Res<Clock>>,
    mut activated: Query<&mut LastActivatedAt>,
    mut commits: MessageWriter<CommitTransitionBatch>,
    mut commands: Commands,
) {
    let fallback = Clock::default();
    let now = Instant::from(clock.as_deref().unwrap_or(&fallback));
    let mut to_commit = Vec::new();
    for (incoming, transition) in &pending {
        if now < transition.deadline {
            continue;
        }
        commands.entity(incoming).try_remove::<Transition>();
        if transition.timeout == TimeoutDisposition::Commit {
            to_commit.push(transition.clone());
            continue;
        }
        if let Ok(mut outgoing) = commands.get_entity(transition.outgoing) {
            outgoing
                .try_insert(TransitionRollback)
                .try_remove::<Retiring>();
        }
        if let Ok(mut timestamp) = activated.get_mut(transition.outgoing) {
            *timestamp = LastActivatedAt(vmux_ecs::UnixMillis::now().0);
        } else {
            commands
                .entity(transition.outgoing)
                .try_insert(LastActivatedAt(vmux_ecs::UnixMillis::now().0));
        }
        for entity in &transition.retire {
            commands.entity(*entity).try_remove::<Retiring>();
        }
    }
    if !to_commit.is_empty() {
        commits.write(CommitTransitionBatch {
            transitions: to_commit,
            retained: Vec::new(),
        });
    }
}

fn schedule_deadline_wake(
    changed: Populated<
        (Entity, &Transition),
        Or<(Changed<Transition>, Without<Deadline<PresentationTimeout>>)>,
    >,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let fallback = Clock::default();
    let now = Instant::from(clock.as_deref().unwrap_or(&fallback));
    for (entity, transition) in &changed {
        if now >= transition.deadline {
            commands
                .entity(entity)
                .try_remove::<Deadline<PresentationTimeout>>();
            continue;
        }
        commands
            .entity(entity)
            .try_insert(Deadline::<PresentationTimeout>::from(transition.deadline));
    }
}

fn detect_changes(
    transitions: Query<(), Changed<Transition>>,
    active: Query<(), (Or<(With<Tab>, With<Stack>)>, Changed<Active>)>,
    children: Query<
        (),
        (
            Changed<Children>,
            Or<(With<Tab>, With<Stack>, With<Pane>, With<PaneSplit>)>,
        ),
    >,
    slots: Query<(), Or<(Changed<SlotCurrent>, Changed<SlotTransition>)>>,
    surfaces: Query<
        (),
        Or<(
            Changed<Browser>,
            Changed<HostsPage>,
            Changed<PageReady>,
            Changed<PagePresented>,
            Changed<SurfacePresentationReady>,
            Changed<PendingWebviewReveal>,
            Changed<SurfaceHandoff>,
            Changed<SurfaceBlocked>,
            Changed<PageTransition>,
        )>,
    >,
    mut dirty: MessageWriter<PresentationDirty>,
) {
    if !transitions.is_empty()
        || !active.is_empty()
        || !children.is_empty()
        || !slots.is_empty()
        || !surfaces.is_empty()
    {
        dirty.write(PresentationDirty);
    }
}

fn detect_state_removals(
    mut active: RemovedComponents<Active>,
    mut slot_transitions: RemovedComponents<SlotTransition>,
    mut ready: RemovedComponents<PageReady>,
    mut presented: RemovedComponents<PagePresented>,
    mut presentation_ready: RemovedComponents<SurfacePresentationReady>,
    mut dirty: MessageWriter<PresentationDirty>,
) {
    let a = active.read().count() > 0;
    let b = slot_transitions.read().count() > 0;
    let c = ready.read().count() > 0;
    let d = presented.read().count() > 0;
    let e = presentation_ready.read().count() > 0;
    if a || b || c || d || e {
        dirty.write(PresentationDirty);
    }
}

fn detect_surface_removals(
    mut pending_reveal: RemovedComponents<PendingWebviewReveal>,
    mut handoff: RemovedComponents<SurfaceHandoff>,
    mut blocked: RemovedComponents<SurfaceBlocked>,
    mut page_transition: RemovedComponents<PageTransition>,
    mut dirty: MessageWriter<PresentationDirty>,
) {
    let a = pending_reveal.read().count() > 0;
    let b = handoff.read().count() > 0;
    let c = blocked.read().count() > 0;
    let d = page_transition.read().count() > 0;
    if a || b || c || d {
        dirty.write(PresentationDirty);
    }
}

fn settle(
    pending: Populated<(Entity, &Transition, Has<Active>)>,
    clock: Option<Res<Clock>>,
    mut readiness: MessageReader<DescendantReadiness>,
    wake: Option<Res<TimeWake>>,
    mut commits: MessageWriter<CommitTransitionBatch>,
    mut commands: Commands,
) {
    let ready_descendants = readiness.read().last().map(|batch| &batch.0);
    let fallback = Clock::default();
    let now = Instant::from(clock.as_deref().unwrap_or(&fallback));
    let mut expired = HashSet::new();
    let mut active_owners = HashMap::new();
    let mut effective = HashMap::new();
    for (incoming, transition, active) in &pending {
        if now >= transition.deadline {
            expired.insert(incoming);
            continue;
        }
        if active {
            active_owners.insert(transition.outgoing, incoming);
        }
        effective.insert(incoming, transition.clone());
    }
    let mut superseded = HashSet::new();
    for (incoming, transition, active) in &pending {
        if active
            || expired.contains(&incoming)
            || !active_owners.contains_key(&transition.outgoing)
        {
            continue;
        }
        superseded.insert(incoming);
        if let Some(transition) = effective.remove(&incoming)
            && let Some(owner) = active_owners.get(&transition.outgoing)
            && let Some(owner_transition) = effective.get_mut(owner)
        {
            let mut retained: HashSet<Entity> = owner_transition.retire.iter().copied().collect();
            for &entity in &transition.retire {
                if retained.insert(entity) {
                    owner_transition.retire.push(entity);
                }
            }
            if owner_transition.reset_tab.is_none() {
                owner_transition.reset_tab = transition.reset_tab;
            }
            if transition.timeout == TimeoutDisposition::Commit {
                owner_transition.timeout = TimeoutDisposition::Commit;
            }
        }
    }
    let mut ready = HashSet::new();
    let mut retained = Vec::new();
    for (incoming, transition, active) in &pending {
        if active
            && let Some(merged) = effective.get(&incoming)
            && merged != transition
        {
            commands.entity(incoming).insert(merged.clone());
        }
        if expired.contains(&incoming) || superseded.contains(&incoming) {
            continue;
        }
        if ready_descendants.is_some_and(|set| set.contains(&incoming)) {
            ready.insert(incoming);
        } else {
            retained.push((incoming, transition.outgoing));
        }
    }
    let mut to_commit = Vec::new();
    for (incoming, original, _) in &pending {
        if expired.contains(&incoming) {
            continue;
        }
        if superseded.contains(&incoming) {
            commands.entity(incoming).try_remove::<Transition>();
            continue;
        }
        if !ready.contains(&incoming) {
            continue;
        }
        let transition = effective.get(&incoming).unwrap_or(original);
        commands.entity(incoming).try_remove::<Transition>();
        to_commit.push(transition.clone());
    }
    if !to_commit.is_empty() {
        commits.write(CommitTransitionBatch {
            transitions: to_commit,
            retained,
        });
    }
    if (!ready.is_empty() || !superseded.is_empty())
        && let Some(wake) = wake
    {
        wake.0.wake_by_ref();
    }
}

fn settle_native(
    pending: Query<(Entity, &Transition, Has<Active>)>,
    retiring: Query<(), With<Retiring>>,
    mut ready_descendants: MessageReader<DescendantReadiness>,
    mut ready_reused: MessageReader<NativeReuseReadiness>,
    clock: Option<Res<Clock>>,
    mut committed: MessageWriter<NativeSelectionCommitted>,
    mut commands: Commands,
) {
    let descendants = ready_descendants.read().last().map(|batch| &batch.0);
    let reused = ready_reused.read().last().map(|batch| &batch.0);
    let fallback = Clock::default();
    let now = Instant::from(clock.as_deref().unwrap_or(&fallback));
    let mut changed = false;
    for (incoming, transition, active) in &pending {
        let cancelable = transition.retire.is_empty()
            && transition.reset_tab.is_none()
            && transition.timeout == TimeoutDisposition::Rollback;
        if !active
            || !cancelable
            || now >= transition.deadline
            || retiring.contains(transition.outgoing)
            || pending.contains(transition.outgoing)
            || !descendants.is_some_and(|set| set.contains(&incoming))
            || !reused.is_some_and(|set| set.contains(&incoming))
        {
            continue;
        }
        commands.entity(incoming).try_remove::<Transition>();
        changed = true;
    }
    if changed {
        committed.write(NativeSelectionCommitted);
    }
}

fn visibility(
    transitions: Query<(Entity, &Transition, Has<Active>), Or<(With<Tab>, With<Stack>)>>,
    mut projection: ParamSet<(
        Query<(Entity, &mut Layer, Has<Active>), Or<(With<Tab>, With<Stack>)>>,
        Query<(&Layer, &mut Node, &mut Visibility), With<Tab>>,
    )>,
) {
    let links = transitions
        .iter()
        .map(|(tab, transition, _)| (tab, transition.outgoing))
        .collect::<HashMap<_, _>>();
    let mut retained = HashSet::new();
    for (tab, _, active) in &transitions {
        if !active {
            continue;
        }
        let mut current = tab;
        for _ in 0..32 {
            let Some(outgoing) = links.get(&current).copied() else {
                break;
            };
            if !retained.insert(outgoing) {
                break;
            }
            current = outgoing;
        }
    }
    {
        let mut items = projection.p0();
        for (entity, mut layer, active) in &mut items {
            let next = if active {
                if links.contains_key(&entity) {
                    Layer::Incoming
                } else {
                    Layer::Current
                }
            } else if retained.contains(&entity) {
                Layer::Retained
            } else {
                Layer::Hidden
            };
            if *layer != next {
                *layer = next;
            }
        }
    }
    let mut tabs = projection.p1();
    for (layer, mut node, mut visibility) in &mut tabs {
        let display = if *layer != super::Layer::Hidden {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
        let next_visibility = if *layer != super::Layer::Hidden {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
        if *visibility != next_visibility {
            *visibility = next_visibility;
        }
    }
}

fn projection_changed(
    active: Query<(), (Or<(With<Tab>, With<Stack>)>, Changed<Active>)>,
    added: Query<(), (Or<(With<Tab>, With<Stack>)>, Added<Layer>)>,
    transitions: Query<(), Changed<Transition>>,
    mut removed_active: RemovedComponents<Active>,
    mut removed_transitions: RemovedComponents<Transition>,
) -> bool {
    let active_removed = removed_active.read().count() > 0;
    let transition_removed = removed_transitions.read().count() > 0;
    !active.is_empty()
        || !added.is_empty()
        || !transitions.is_empty()
        || active_removed
        || transition_removed
}
