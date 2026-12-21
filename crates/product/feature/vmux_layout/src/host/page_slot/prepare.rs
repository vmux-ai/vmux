use std::time::Duration;

use bevy::ecs::schedule::ApplyDeferred;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use vmux_ecs::page::{HostsPage, PageReady};
use vmux_ecs::{PageMetadata, PageNavigation, PagePresented};

use crate::cef::Browser;
use crate::hosted_page::{
    SurfaceHandoff, SurfaceHandoffFailed, SurfacePaintReady, SurfacePresentationReady,
    SurfaceTransitionReady,
};
use crate::presentation::Projection;

use super::SlotStep;
use super::state::{AckKind, Current, CurrentOps, SurfaceOpacity, Transition};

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
        let handoff_ops = crate::hosted_page::SurfaceHandoffOps(handoff);
        let current = self
            .currents
            .get(stack)
            .ok()
            .and_then(|current| CurrentOps(current).surface())
            .filter(|surface| {
                self.parents
                    .get(*surface)
                    .is_ok_and(|parent| parent.parent() == stack)
            })
            .or_else(|| handoff_ops.retain_visible().then_some(incoming))
            .or_else(|| {
                handoff_ops
                    .previous()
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
        let committed = handoff_ops
            .fallback()
            .cloned()
            .or_else(|| {
                current
                    .filter(|surface| *surface != incoming)
                    .and_then(|surface| self.metadata.get(surface).ok().cloned())
            })
            .or_else(|| {
                self.currents
                    .get(stack)
                    .ok()
                    .filter(|current| !CurrentOps(current).metadata().url.is_empty())
                    .map(|current| CurrentOps(current).metadata().clone())
            })
            .or_else(|| {
                previous_stack.and_then(|stack| {
                    self.currents
                        .get(stack)
                        .ok()
                        .filter(|current| !CurrentOps(current).metadata().url.is_empty())
                        .map(|current| CurrentOps(current).metadata().clone())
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
    handoffs: Query<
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
    presentation: Projection,
    navigations: Query<&PageNavigation>,
    clock: Option<Res<vmux_ecs::time::Clock>>,
    mut commands: Commands,
) {
    let now = clock
        .as_deref()
        .map_or_else(std::time::Instant::now, |clock| {
            vmux_ecs::time::ClockOps(clock).now()
        });
    for (incoming, handoff, parent, ready, painted, native_presented, presented, failed) in
        &handoffs
    {
        let stack = parent.parent();
        let handoff_ops = crate::hosted_page::SurfaceHandoffOps(handoff);
        if !navigations
            .get(stack)
            .is_ok_and(|navigation| handoff_ops.matches(navigation))
        {
            continue;
        }
        let previous_stack = presentation.retained(stack);
        let (current, pending, committed) =
            resolver.resolve(stack, incoming, handoff, previous_stack);
        let mut transition =
            Transition::new(handoff_ops.navigation(), incoming, Duration::from_secs(10));
        transition.deadline = now.checked_add(Duration::from_secs(10));
        transition.previous = handoff_ops.previous().to_vec();
        if let Some(current) = current
            && current != incoming
            && !transition.previous.contains(&current)
        {
            transition.previous.push(current);
        }
        if failed {
            transition.readiness.advance(
                &mut transition.phase,
                &mut transition.deadline,
                AckKind::Failed,
            );
        } else {
            if ready {
                transition.readiness.advance(
                    &mut transition.phase,
                    &mut transition.deadline,
                    AckKind::Loaded,
                );
            }
            if painted {
                transition.readiness.advance(
                    &mut transition.phase,
                    &mut transition.deadline,
                    AckKind::Painted,
                );
            }
            if native_presented || (!hosted.contains(incoming) && presented) {
                transition.readiness.advance(
                    &mut transition.phase,
                    &mut transition.deadline,
                    AckKind::Presented,
                );
            }
        }
        commands
            .entity(stack)
            .insert((Current::new(current, committed), transition, pending));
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
