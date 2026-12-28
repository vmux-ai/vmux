use bevy_app::prelude::*;
use bevy_ecs::entity::EntityHashSet;
use bevy_ecs::prelude::*;
use vmux_cef::prelude::BinIpcBlocked;
use vmux_contract::PageNavigation;
use vmux_ecs::page::{HostsPage, PageReady};
use vmux_ecs::time::{Deadline, DeadlinePlugin, TimeWake};
use vmux_ecs::{CascadeRemovePlugin, PageMetadata, PagePresented};
use vmux_flex::prelude::Visibility;

use crate::cef::Browser;
use crate::hosted_page::{
    HandoffCommitSet, RetiredSurface, SurfaceBlocked, SurfaceHandoff, SurfaceHandoffFailed,
    SurfaceInteractionRestore, SurfacePaintReady, SurfacePresentationReady,
};
use crate::presentation::Layer;
use crate::stack::Stack;

use prepare::PreparePlugin;
use state::AckKind;
pub use state::{Ack, Current, Phase, ReadinessAdvance, SurfaceOpacity, Transition};

mod prepare;
mod state;
#[cfg(test)]
mod tests;

pub struct PageSlotPlugin;

struct PageSlotTimeout;

impl Plugin for PageSlotPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            DeadlinePlugin::<PageSlotTimeout>::default(),
            CascadeRemovePlugin::<Transition, Deadline<PageSlotTimeout>>::default(),
            CascadeRemovePlugin::<PageNavigation, Transition>::default(),
            PreparePlugin,
        ))
        .init_resource::<ReadinessWake>()
        .add_message::<Ack>()
        .add_observer(queue_wake::<PageReady>)
        .add_observer(queue_wake::<SurfacePaintReady>)
        .add_observer(queue_wake::<SurfacePresentationReady>)
        .add_observer(queue_wake::<PagePresented>)
        .add_observer(queue_wake::<SurfaceHandoffFailed>)
        .configure_sets(
            PostUpdate,
            (SlotStep::Reconcile, SlotStep::Prepare, SlotStep::Advance)
                .chain()
                .in_set(PageSlotSet)
                .before(HandoffCommitSet),
        )
        .add_systems(
            PostUpdate,
            (reconcile, discard_superseded)
                .chain()
                .in_set(SlotStep::Reconcile),
        )
        .configure_sets(
            PostUpdate,
            (
                AdvancePhase::Metadata,
                AdvancePhase::Acknowledge,
                AdvancePhase::Timeout,
            )
                .chain()
                .in_set(SlotStep::Advance),
        )
        .add_systems(PostUpdate, refresh_pending.in_set(AdvancePhase::Metadata))
        .add_systems(
            PostUpdate,
            (collect, apply).chain().in_set(AdvancePhase::Acknowledge),
        )
        .add_systems(
            PostUpdate,
            (expire, schedule_deadline_wake)
                .chain()
                .in_set(AdvancePhase::Timeout),
        )
        .add_systems(Last, flush_wake);
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PageSlotSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum SlotStep {
    Reconcile,
    Prepare,
    Advance,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum AdvancePhase {
    Metadata,
    Acknowledge,
    Timeout,
}

#[derive(Resource, Default)]
struct ReadinessWake(bool);

fn queue_wake<T: Component>(_: On<Add<T>>, mut pending: ResMut<ReadinessWake>) {
    pending.0 = true;
}

fn flush_wake(mut pending: ResMut<ReadinessWake>, wake: Option<Res<TimeWake>>) {
    if pending.0
        && let Some(wake) = wake
    {
        wake.0.wake_by_ref();
    }
    pending.0 = false;
}

fn reconcile(
    mut removed: RemovedComponents<Browser>,
    navigations: Query<&PageNavigation>,
    mut stacks: Query<(Entity, &mut Current, Option<&Transition>)>,
    mut commands: Commands,
) {
    let removed = removed.read().collect::<EntityHashSet>();
    if removed.is_empty() {
        return;
    }
    for (stack, mut current, transition) in &mut stacks {
        if current
            .surface
            .is_some_and(|surface| removed.contains(&surface))
        {
            current.surface = None;
        }
        let Some(transition) = transition else {
            continue;
        };
        if removed.contains(&transition.incoming) {
            if !navigations
                .get(stack)
                .is_ok_and(|navigation| navigation.0 == transition.request)
            {
                continue;
            }
            let mut restore = transition.previous.clone();
            if let Some(surface) = current.surface
                && !restore.contains(&surface)
            {
                restore.push(surface);
            }
            for surface in restore {
                if let Ok(mut surface) = commands.get_entity(surface) {
                    surface
                        .try_insert((Visibility::Visible, SurfaceInteractionRestore))
                        .try_remove::<(
                            SurfaceBlocked,
                            BinIpcBlocked,
                            SurfaceOpacity,
                            RetiredSurface,
                        )>();
                }
            }
            commands
                .entity(stack)
                .try_insert(current.metadata.clone())
                .try_remove::<(PageNavigation, Transition)>();
            continue;
        }
    }
}

fn discard_superseded(
    changed: Populated<
        (Entity, &Transition, Option<&PageNavigation>),
        Or<(Changed<Transition>, Changed<PageNavigation>)>,
    >,
    mut commands: Commands,
) {
    for (stack, transition, navigation) in &changed {
        if navigation.is_some_and(|navigation| navigation.0 == transition.request) {
            continue;
        }
        commands.entity(stack).remove::<Transition>();
    }
}

fn collect(
    handoffs: Populated<
        (
            Entity,
            &SurfaceHandoff,
            Option<Ref<PageReady>>,
            Option<Ref<SurfacePaintReady>>,
            Option<Ref<SurfacePresentationReady>>,
            Option<Ref<PagePresented>>,
            Option<Ref<SurfaceHandoffFailed>>,
            Has<HostsPage>,
        ),
        Or<(
            Added<PageReady>,
            Added<SurfacePaintReady>,
            Added<SurfacePresentationReady>,
            Added<PagePresented>,
            Added<SurfaceHandoffFailed>,
        )>,
    >,
    mut acknowledgements: MessageWriter<Ack>,
) {
    for (surface, handoff, ready, painted, native_presented, presented, failed, hosted) in &handoffs
    {
        let failed = failed.is_some_and(|failed| failed.is_added());
        let ready = ready.is_some_and(|ready| ready.is_added());
        let painted = painted.is_some_and(|painted| painted.is_added());
        let native_presented = native_presented.is_some_and(|presented| presented.is_added());
        let presented = presented.is_some_and(|presented| presented.is_added());
        let navigation = handoff.navigation;
        if failed {
            acknowledgements.write(Ack {
                surface,
                request: navigation,
                kind: AckKind::Failed,
            });
            continue;
        }
        if ready {
            acknowledgements.write(Ack {
                surface,
                request: navigation,
                kind: AckKind::Loaded,
            });
        }
        if painted {
            acknowledgements.write(Ack {
                surface,
                request: navigation,
                kind: AckKind::Painted,
            });
        }
        if native_presented || (!hosted && presented) {
            acknowledgements.write(Ack {
                surface,
                request: navigation,
                kind: AckKind::Presented,
            });
        }
    }
}

fn refresh_pending(
    metadata: Populated<
        (Entity, &PageMetadata, &ChildOf),
        (With<Browser>, Without<Stack>, Changed<PageMetadata>),
    >,
    transitions: Query<&Transition, With<Stack>>,
    mut currents: Query<&mut Current, With<Stack>>,
    mut stacks: Query<&mut PageMetadata, With<Stack>>,
) {
    for (surface, pending, parent) in &metadata {
        let stack = parent.parent();
        if let Ok(transition) = transitions.get(stack) {
            if transition.incoming != surface {
                continue;
            }
        } else {
            let Ok(mut current) = currents.get_mut(stack) else {
                continue;
            };
            if current.surface != Some(surface) {
                continue;
            }
            if current.metadata != *pending {
                current.metadata.clone_from(pending);
            }
        }
        let Ok(mut projected) = stacks.get_mut(stack) else {
            continue;
        };
        if *projected != *pending {
            projected.clone_from(pending);
        }
    }
}

fn expire(
    mut transitions: Populated<(&Current, &mut Transition, Option<&Layer>)>,
    handoffs: Query<&SurfaceHandoff>,
    clock: Option<Res<vmux_ecs::time::Clock>>,
) {
    let now = clock
        .as_deref()
        .map_or_else(std::time::Instant::now, |clock| clock.now());
    for (current, mut transition, layer) in &mut transitions {
        let terminal = matches!(transition.phase, Phase::Committed | Phase::Failed);
        let timed_out = !terminal && transition.deadline.is_some_and(|deadline| now >= deadline);
        if !timed_out {
            continue;
        }
        let unstarted_hidden = layer == Some(&Layer::Hidden)
            && handoffs
                .get(transition.incoming)
                .is_ok_and(|handoff| !handoff.navigation_started);
        if current.surface.is_none() || unstarted_hidden {
            transition.deadline = None;
            continue;
        }
        if !matches!(transition.phase, Phase::Committed | Phase::Failed) {
            transition.phase = Phase::Failed;
            transition.deadline = None;
        }
    }
}

fn apply(
    mut acknowledgements: PopulatedMessageReader<Ack>,
    parents: Query<&ChildOf>,
    navigations: Query<&PageNavigation>,
    mut transitions: Query<&mut Transition>,
) {
    for acknowledgement in acknowledgements.read() {
        let Ok(parent) = parents.get(acknowledgement.surface) else {
            continue;
        };
        let stack = parent.parent();
        if !navigations
            .get(stack)
            .is_ok_and(|navigation| navigation.0 == acknowledgement.request)
        {
            continue;
        }
        let Ok(mut transition) = transitions.get_mut(stack) else {
            continue;
        };
        if transition.incoming != acknowledgement.surface
            || transition.request != acknowledgement.request
        {
            continue;
        }
        let transition = &mut *transition;
        let _ = ReadinessAdvance::from((
            &mut transition.readiness,
            &mut transition.phase,
            &mut transition.deadline,
            acknowledgement.kind,
        ));
    }
}

fn schedule_deadline_wake(
    changed: Populated<
        (Entity, &Transition),
        Or<(Changed<Transition>, Without<Deadline<PageSlotTimeout>>)>,
    >,
    clock: Option<Res<vmux_ecs::time::Clock>>,
    mut commands: Commands,
) {
    let now = clock
        .as_deref()
        .map_or_else(std::time::Instant::now, |clock| clock.now());
    for (entity, transition) in &changed {
        let terminal = matches!(transition.phase, Phase::Committed | Phase::Failed);
        let timed_out = !terminal && transition.deadline.is_some_and(|deadline| now >= deadline);
        if terminal || timed_out {
            commands
                .entity(entity)
                .try_remove::<Deadline<PageSlotTimeout>>();
            continue;
        }
        let Some(deadline) = transition.deadline else {
            continue;
        };
        commands
            .entity(entity)
            .try_insert(Deadline::<PageSlotTimeout>::at(deadline));
    }
}
