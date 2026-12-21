use std::collections::{HashMap, HashSet};

use bevy::ecs::schedule::ApplyDeferred;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use vmux_ecs::LastActivatedAt;
use vmux_ecs::page::{HostsPage, PageReady};
use vmux_ecs::time::{Clock, ClockOps, Deadline, DeadlinePlugin, DeadlineSet, TimeWake};
use vmux_ecs::{Active, PagePresented, PageTransition};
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

use super::readiness::PresentationReadiness;
use super::transition::{
    Layer, Retired, Retiring, TimeoutDisposition, Transition, TransitionCommit, TransitionRollback,
};

pub(super) struct CommitPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PresentationSettleSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PresentationFlushSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NativePresentationSet {
    Place,
    Settle,
    Sync,
    Finalize,
}

#[derive(Message, Clone, Copy)]
pub struct NativeSurfaceReused {
    pub surface: Entity,
}

#[derive(Message, Clone, Copy)]
pub struct NativeSelectionCommitted;

struct PresentationTimeout;

impl Plugin for CommitPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(DeadlinePlugin::<PresentationTimeout>::default())
            .add_message::<NativeSurfaceReused>()
            .add_message::<NativeSelectionCommitted>()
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
            .add_observer(wake)
            .add_systems(
                First,
                (expire, ApplyDeferred, retire)
                    .chain()
                    .after(DeadlineSet::Fire),
            )
            .add_systems(Update, schedule_deadline_wake)
            .add_systems(
                PostUpdate,
                settle
                    .in_set(PresentationSettleSet)
                    .after(PageSlotSet)
                    .after(HandoffCommitSet)
                    .run_if(changed),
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
                (settle_native, ApplyDeferred, visibility, ApplyDeferred)
                    .chain()
                    .in_set(NativePresentationSet::Settle)
                    .run_if(on_message::<NativeSurfaceReused>),
            );
    }
}

fn wake(_: On<Add<Transition>>, wake: Option<Res<TimeWake>>) {
    if let Some(wake) = wake {
        wake.0.wake_by_ref();
    }
}

fn expire(
    pending: Query<(Entity, &Transition)>,
    clock: Option<Res<Clock>>,
    mut activated: Query<&mut LastActivatedAt>,
    mut commit: TransitionCommit,
) {
    let fallback = Clock::real();
    let now = ClockOps(clock.as_deref().unwrap_or(&fallback)).now();
    let mut retired = HashSet::new();
    for (incoming, transition) in &pending {
        if now < transition.deadline {
            continue;
        }
        commit.commands.entity(incoming).try_remove::<Transition>();
        if transition.timeout == TimeoutDisposition::Commit {
            commit.apply(transition, &mut retired);
            continue;
        }
        if let Ok(mut outgoing) = commit.commands.get_entity(transition.outgoing) {
            outgoing
                .try_insert(TransitionRollback)
                .try_remove::<Retiring>();
        }
        if let Ok(mut timestamp) = activated.get_mut(transition.outgoing) {
            *timestamp = LastActivatedAt::now();
        } else {
            commit
                .commands
                .entity(transition.outgoing)
                .try_insert(LastActivatedAt::now());
        }
        for entity in &transition.retire {
            commit.commands.entity(*entity).try_remove::<Retiring>();
        }
    }
    for entity in retired.iter().copied() {
        commit.commands.entity(entity).try_insert(Retired);
    }
}

#[allow(clippy::type_complexity)]
fn schedule_deadline_wake(
    changed: Query<
        (Entity, &Transition),
        Or<(Changed<Transition>, Without<Deadline<PresentationTimeout>>)>,
    >,
    clock: Option<Res<Clock>>,
    mut removed: RemovedComponents<Transition>,
    mut commands: Commands,
) {
    let fallback = Clock::real();
    let now = ClockOps(clock.as_deref().unwrap_or(&fallback)).now();
    for entity in removed.read() {
        commands
            .entity(entity)
            .try_remove::<Deadline<PresentationTimeout>>();
    }
    for (entity, transition) in &changed {
        if now >= transition.deadline {
            commands
                .entity(entity)
                .try_remove::<Deadline<PresentationTimeout>>();
            continue;
        }
        commands
            .entity(entity)
            .try_insert(Deadline::<PresentationTimeout>::at(transition.deadline));
    }
}

#[derive(SystemParam)]
struct PresentationChanges<'w, 's> {
    transitions: Query<'w, 's, (), Changed<Transition>>,
    active: Query<'w, 's, (), (Or<(With<Tab>, With<Stack>)>, Changed<Active>)>,
    children: Query<
        'w,
        's,
        (),
        (
            Changed<Children>,
            Or<(With<Tab>, With<Stack>, With<Pane>, With<PaneSplit>)>,
        ),
    >,
    slots: Query<'w, 's, (), Or<(Changed<SlotCurrent>, Changed<SlotTransition>)>>,
    surfaces: Query<
        'w,
        's,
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
    removed_active: RemovedComponents<'w, 's, Active>,
    removed_slot_transitions: RemovedComponents<'w, 's, SlotTransition>,
    removed_ready: RemovedComponents<'w, 's, PageReady>,
    removed_presented: RemovedComponents<'w, 's, PagePresented>,
    removed_presentation_ready: RemovedComponents<'w, 's, SurfacePresentationReady>,
    removed_pending_reveal: RemovedComponents<'w, 's, PendingWebviewReveal>,
    removed_handoff: RemovedComponents<'w, 's, SurfaceHandoff>,
    removed_blocked: RemovedComponents<'w, 's, SurfaceBlocked>,
    removed_page_transition: RemovedComponents<'w, 's, PageTransition>,
}

impl PresentationChanges<'_, '_> {
    fn take(&mut self) -> bool {
        let removed = self.removed_active.read().count() > 0
            || self.removed_slot_transitions.read().count() > 0
            || self.removed_ready.read().count() > 0
            || self.removed_presented.read().count() > 0
            || self.removed_presentation_ready.read().count() > 0
            || self.removed_pending_reveal.read().count() > 0
            || self.removed_handoff.read().count() > 0
            || self.removed_blocked.read().count() > 0
            || self.removed_page_transition.read().count() > 0;
        !self.transitions.is_empty()
            || !self.active.is_empty()
            || !self.children.is_empty()
            || !self.slots.is_empty()
            || !self.surfaces.is_empty()
            || removed
    }
}

fn changed(mut changes: PresentationChanges) -> bool {
    changes.take()
}

#[derive(SystemParam)]
struct PendingTransitions<'w, 's> {
    pending: Query<'w, 's, (Entity, &'static Transition, Has<Active>)>,
    clock: Option<Res<'w, Clock>>,
}

impl PendingTransitions<'_, '_> {
    fn resolve(
        &self,
    ) -> (
        HashSet<Entity>,
        HashSet<Entity>,
        HashMap<Entity, Transition>,
    ) {
        let fallback = Clock::real();
        let now = ClockOps(self.clock.as_deref().unwrap_or(&fallback)).now();
        let expired = self
            .pending
            .iter()
            .filter_map(|(incoming, transition, _)| {
                (now >= transition.deadline).then_some(incoming)
            })
            .collect::<HashSet<_>>();
        let active_owners = self
            .pending
            .iter()
            .filter(|(incoming, _, active)| *active && !expired.contains(incoming))
            .map(|(incoming, transition, _)| (transition.outgoing, incoming))
            .collect::<HashMap<_, _>>();
        let superseded = self
            .pending
            .iter()
            .filter(|(incoming, transition, active)| {
                !*active
                    && !expired.contains(incoming)
                    && active_owners.contains_key(&transition.outgoing)
            })
            .map(|(incoming, _, _)| incoming)
            .collect::<HashSet<_>>();
        let mut effective = self
            .pending
            .iter()
            .filter(|(incoming, _, _)| !expired.contains(incoming))
            .map(|(incoming, transition, _)| (incoming, transition.clone()))
            .collect::<HashMap<_, _>>();
        for incoming in &superseded {
            if let Some(transition) = effective.remove(incoming)
                && let Some(owner) = active_owners.get(&transition.outgoing)
                && let Some(owner_transition) = effective.get_mut(owner)
            {
                let mut retained = owner_transition
                    .retire
                    .iter()
                    .copied()
                    .collect::<HashSet<_>>();
                for entity in &transition.retire {
                    if retained.insert(*entity) {
                        owner_transition.retire.push(*entity);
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
        (expired, superseded, effective)
    }
}

fn settle(
    pending: PendingTransitions,
    readiness: PresentationReadiness,
    wake: Option<Res<TimeWake>>,
    mut commit: TransitionCommit,
) {
    if pending.pending.is_empty() {
        return;
    }
    let (expired, superseded, effective) = pending.resolve();
    for (incoming, transition, active) in &pending.pending {
        if active
            && let Some(merged) = effective.get(&incoming)
            && merged != transition
        {
            commit.commands.entity(incoming).insert(merged.clone());
        }
    }
    let ready = pending
        .pending
        .iter()
        .filter_map(|(incoming, _, _)| {
            if expired.contains(&incoming) || superseded.contains(&incoming) {
                return None;
            }
            readiness.descendant(incoming).then_some(incoming)
        })
        .collect::<HashSet<_>>();
    let retained = pending
        .pending
        .iter()
        .filter(|(incoming, _, _)| {
            !expired.contains(incoming)
                && !superseded.contains(incoming)
                && !ready.contains(incoming)
        })
        .map(|(incoming, transition, _)| (incoming, transition.outgoing))
        .collect::<Vec<_>>();
    let mut retired = HashSet::new();
    for (incoming, original, _) in &pending.pending {
        if expired.contains(&incoming) {
            continue;
        }
        if superseded.contains(&incoming) {
            commit.commands.entity(incoming).try_remove::<Transition>();
            continue;
        }
        if !ready.contains(&incoming) {
            continue;
        }
        let transition = effective.get(&incoming).unwrap_or(original);
        commit.commands.entity(incoming).try_remove::<Transition>();
        commit.apply(transition, &mut retired);
    }
    let retained_outgoing = retained
        .iter()
        .filter_map(|(owner, outgoing)| (!retired.contains(owner)).then_some(*outgoing))
        .collect::<HashSet<_>>();
    for entity in retired.iter().copied() {
        if retained_outgoing.contains(&entity) {
            continue;
        }
        if let Ok(mut entity) = commit.commands.get_entity(entity) {
            entity.try_insert(Retired);
        }
    }
    if (!ready.is_empty() || !superseded.is_empty())
        && let Some(wake) = wake
    {
        wake.0.wake_by_ref();
    }
}

fn retire(retired: Query<Entity, With<Retired>>, mut commands: Commands) {
    for entity in &retired {
        if let Ok(mut entity) = commands.get_entity(entity) {
            entity.try_despawn();
        }
    }
}

fn settle_native(
    mut reused: MessageReader<NativeSurfaceReused>,
    pending: Query<(Entity, &Transition, Has<Active>)>,
    retiring: Query<(), With<Retiring>>,
    readiness: PresentationReadiness,
    clock: Option<Res<Clock>>,
    mut committed: MessageWriter<NativeSelectionCommitted>,
    mut commands: Commands,
) {
    let mut surfaces = HashSet::new();
    for event in reused.read() {
        surfaces.insert(event.surface);
    }
    let fallback = Clock::real();
    let now = ClockOps(clock.as_deref().unwrap_or(&fallback)).now();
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
            || !readiness.descendant(incoming)
            || readiness.reused_branch(incoming, &surfaces) != Some(true)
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
        let display = if super::LayerOps(*layer).visible() {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
        let next_visibility = if super::LayerOps(*layer).visible() {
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
