use std::time::{Duration, Instant};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ApplyDeferred;
use bevy_ecs::system::SystemParam;
use vmux_contract::PageNavigation;
use vmux_ecs::page::{HostsPage, PageReady};
use vmux_ecs::time::Clock;
use vmux_ecs::{PageMetadata, PagePresented};

use crate::cef::Browser;
use crate::hosted_page::{
    SurfaceHandoff, SurfaceHandoffFailed, SurfacePaintReady, SurfacePresentationReady,
    SurfaceTransitionReady,
};
use crate::presentation::Transition as PresentationTransition;

use super::SlotStep;
use super::state::{AckKind, Current, SurfaceOpacity, Transition};

pub(super) struct PreparePlugin;

impl Plugin for PreparePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            (prepare, ApplyDeferred).chain().in_set(SlotStep::Prepare),
        );
    }
}

#[derive(SystemParam)]
struct SlotMetadataResolver<'w, 's> {
    currents: Query<'w, 's, &'static Current>,
    parents: Query<'w, 's, &'static ChildOf>,
    metadata: Query<'w, 's, &'static PageMetadata>,
    surfaces: Query<'w, 's, (), With<Browser>>,
}

impl SlotMetadataResolver<'_, '_> {
    fn resolve(
        &self,
        stack: Entity,
        incoming: Entity,
        handoff: &SurfaceHandoff,
        previous_stack: Option<Entity>,
    ) -> (Option<Entity>, PageMetadata, PageMetadata) {
        let current = self
            .currents
            .get(stack)
            .ok()
            .and_then(|current| current.surface)
            .filter(|surface| {
                self.parents
                    .get(*surface)
                    .is_ok_and(|parent| parent.parent() == stack)
            })
            .or_else(|| handoff.retain_visible.then_some(incoming))
            .or_else(|| {
                handoff
                    .previous
                    .iter()
                    .copied()
                    .find(|surface| self.surfaces.contains(*surface))
            });
        let pending = self
            .metadata
            .get(incoming)
            .ok()
            .cloned()
            .or_else(|| self.metadata.get(stack).ok().cloned())
            .unwrap_or_default();
        let committed = handoff
            .fallback
            .clone()
            .or_else(|| {
                current
                    .filter(|surface| *surface != incoming)
                    .and_then(|surface| self.metadata.get(surface).ok().cloned())
            })
            .or_else(|| {
                self.currents
                    .get(stack)
                    .ok()
                    .filter(|current| !current.metadata.url.is_empty())
                    .map(|current| current.metadata.clone())
            })
            .or_else(|| {
                previous_stack.and_then(|stack| {
                    self.currents
                        .get(stack)
                        .ok()
                        .filter(|current| !current.metadata.url.is_empty())
                        .map(|current| current.metadata.clone())
                })
            })
            .or_else(|| previous_stack.and_then(|stack| self.metadata.get(stack).ok().cloned()))
            .or_else(|| {
                self.metadata
                    .get(stack)
                    .ok()
                    .filter(|current| !current.url.is_empty() && current.url != pending.url)
                    .cloned()
            })
            .or_else(|| current.and_then(|surface| self.metadata.get(surface).ok().cloned()))
            .unwrap_or_default();
        (current, pending, committed)
    }
}

fn prepare(
    handoffs: Populated<
        (
            Entity,
            &SurfaceHandoff,
            &ChildOf,
            Has<PageReady>,
            Has<SurfacePaintReady>,
            Has<SurfacePresentationReady>,
            Has<PagePresented>,
            Has<SurfaceHandoffFailed>,
        ),
        Changed<SurfaceHandoff>,
    >,
    resolver: SlotMetadataResolver,
    hosted: Query<(), With<HostsPage>>,
    transitions: Query<&PresentationTransition>,
    navigations: Query<&PageNavigation>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    for (incoming, handoff, parent, ready, painted, native_presented, presented, failed) in
        &handoffs
    {
        let stack = parent.parent();
        if !navigations
            .get(stack)
            .is_ok_and(|navigation| navigation.0 == handoff.navigation)
        {
            continue;
        }
        let mut current_stack = stack;
        let mut previous_stack = None;
        let mut visited = Vec::new();
        for _ in 0..32 {
            if visited.contains(&current_stack) {
                break;
            }
            visited.push(current_stack);
            let Ok(step) = transitions.get(current_stack) else {
                break;
            };
            previous_stack = Some(step.outgoing);
            current_stack = step.outgoing;
        }
        let (current, pending, committed) =
            resolver.resolve(stack, incoming, handoff, previous_stack);
        let mut transition =
            Transition::from((handoff.navigation, incoming, Duration::from_secs(10)));
        transition.deadline = now.checked_add(Duration::from_secs(10));
        transition.previous = handoff.previous.clone();
        if let Some(current) = current
            && current != incoming
            && !transition.previous.contains(&current)
        {
            transition.previous.push(current);
        }
        if failed {
            let _ = super::ReadinessAdvance::from((
                &mut transition.readiness,
                &mut transition.phase,
                &mut transition.deadline,
                AckKind::Failed,
            ));
        } else {
            if ready {
                let _ = super::ReadinessAdvance::from((
                    &mut transition.readiness,
                    &mut transition.phase,
                    &mut transition.deadline,
                    AckKind::Loaded,
                ));
            }
            if painted {
                let _ = super::ReadinessAdvance::from((
                    &mut transition.readiness,
                    &mut transition.phase,
                    &mut transition.deadline,
                    AckKind::Painted,
                ));
            }
            if native_presented || (!hosted.contains(incoming) && presented) {
                let _ = super::ReadinessAdvance::from((
                    &mut transition.readiness,
                    &mut transition.phase,
                    &mut transition.deadline,
                    AckKind::Presented,
                ));
            }
        }
        commands.entity(stack).insert((
            Current {
                surface: current,
                metadata: committed,
            },
            transition,
            pending,
        ));
        commands
            .entity(incoming)
            .try_insert(SurfaceOpacity(1.0))
            .try_remove::<SurfaceTransitionReady>();
        if let Some(current) = current
            && current != incoming
        {
            commands.entity(current).try_insert(SurfaceOpacity(1.0));
        }
    }
}
