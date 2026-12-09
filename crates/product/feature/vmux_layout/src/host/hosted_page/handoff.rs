use std::collections::HashSet;
use std::time::Duration;

use bevy::ecs::schedule::ApplyDeferred;
use bevy::ecs::system::{SystemParam, command};
use bevy::prelude::*;
use bevy_cef::prelude::{BinIpcBlocked, UiInput};
use vmux_api::error::{ErrorPageData, FAILED_TO_LOAD};
use vmux_ecs::page::{HostHistory, HostHistoryObserve, PageActivated, PageReady};
use vmux_ecs::{PageIdentity, PageMetadata, PageNavigation, PageOpenId, PageTransition};
use vmux_flex::prelude::Visibility;
use vmux_ui::i18n;

use crate::cef::Browser;
use crate::page_slot::{Current, PageSlotSet, Phase, SurfaceOpacity, Transition};
use crate::presentation::PresentationSettleSet;
use crate::{ErrorPage, PendingWebviewReveal};

use super::{
    HandoffCommitSet, RetiredSurface, SurfaceBlocked, SurfaceHandoff, SurfaceHandoffFailed,
    SurfaceInteractionRestore, SurfacePaintReady, SurfacePresentationReady, SurfaceTransitionReady,
};

pub(super) struct HandoffPlugin;

impl Plugin for HandoffPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            finish
                .in_set(HandoffCommitSet)
                .run_if(state_changed)
                .after(PageSlotSet),
        )
        .add_systems(
            PostUpdate,
            ApplyDeferred
                .after(HandoffCommitSet)
                .before(PresentationSettleSet),
        );
    }
}

fn state_changed(
    transitions: Query<(), Changed<Transition>>,
    handoffs: Query<(), Changed<SurfaceHandoff>>,
    navigations: Query<(), Changed<PageNavigation>>,
    mut removed_transitions: RemovedComponents<Transition>,
    mut removed_navigations: RemovedComponents<PageNavigation>,
) -> bool {
    let transition_removed = removed_transitions.read().count() > 0;
    let navigation_removed = removed_navigations.read().count() > 0;
    !transitions.is_empty()
        || !handoffs.is_empty()
        || !navigations.is_empty()
        || transition_removed
        || navigation_removed
}

#[derive(SystemParam)]
struct PreviousSurfaces<'w, 's> {
    transitions: Query<'w, 's, (), With<PageTransition>>,
}

impl PreviousSurfaces<'_, '_> {
    fn restore_previous(
        &self,
        handoff: &SurfaceHandoff,
        current: Option<Entity>,
        commands: &mut Commands,
    ) -> bool {
        let mut restored = false;
        for previous in &handoff.previous {
            if self.transitions.contains(*previous) {
                if current != Some(*previous) {
                    commands.entity(*previous).try_despawn();
                }
                continue;
            }
            if let Ok(mut previous) = commands.get_entity(*previous) {
                previous
                    .try_insert((Visibility::Visible, SurfaceInteractionRestore))
                    .try_remove::<(RetiredSurface, SurfaceBlocked, BinIpcBlocked)>();
                restored = true;
            }
        }
        restored
    }
}

#[derive(SystemParam)]
struct RollbackLookup<'w, 's> {
    handoffs: Query<'w, 's, (Entity, &'static SurfaceHandoff, &'static ChildOf)>,
}

impl RollbackLookup<'_, '_> {
    fn find_target(
        &self,
        entity: Entity,
        stack: Entity,
        handoff: &SurfaceHandoff,
        fallback: Option<&PageMetadata>,
    ) -> Option<(Entity, PageMetadata, Vec<Entity>)> {
        if super::SurfaceHandoffOps(handoff).retain_visible() {
            return fallback
                .cloned()
                .map(|fallback| (entity, fallback, handoff.previous.clone()));
        }
        handoff.previous.iter().find_map(|previous| {
            let (_, previous_handoff, previous_parent) = self.handoffs.get(*previous).ok()?;
            if previous_parent.parent() != stack
                || !super::SurfaceHandoffOps(previous_handoff).retain_visible()
            {
                return None;
            }
            let fallback = previous_handoff.fallback.clone()?;
            let mut rollback_previous = handoff
                .previous
                .iter()
                .copied()
                .filter(|candidate| candidate != previous)
                .collect::<Vec<_>>();
            for candidate in &previous_handoff.previous {
                if *candidate != *previous && !rollback_previous.contains(candidate) {
                    rollback_previous.push(*candidate);
                }
            }
            Some((*previous, fallback, rollback_previous))
        })
    }
}

#[derive(SystemParam)]
struct HandoffFailure<'w, 's> {
    metadata: Query<'w, 's, &'static PageMetadata>,
    previous_surfaces: PreviousSurfaces<'w, 's>,
    rollback: RollbackLookup<'w, 's>,
}

impl HandoffFailure<'_, '_> {
    #[allow(clippy::too_many_arguments)]
    fn handle(
        &self,
        entity: Entity,
        stack: Entity,
        handoff: &SurfaceHandoff,
        current: Option<&Current>,
        intent: Option<&PageMetadata>,
        now: Duration,
        commands: &mut Commands,
    ) {
        if handoff.error_fallback {
            self.previous_surfaces.restore_previous(
                handoff,
                current.and_then(|current| crate::page_slot::CurrentOps(current).surface()),
                commands,
            );
            let mut stack_commands = commands.entity(stack);
            if let Some(current) = current {
                stack_commands.try_insert(crate::page_slot::CurrentOps(current).metadata().clone());
            }
            stack_commands.try_remove::<(PageNavigation, Transition)>();
            commands
                .entity(entity)
                .try_remove::<SurfaceOpacity>()
                .try_despawn();
            return;
        }
        let fallback = current
            .map(|current| crate::page_slot::CurrentOps(current).metadata().clone())
            .filter(|metadata| !metadata.url.is_empty())
            .or_else(|| {
                handoff
                    .previous
                    .iter()
                    .filter(|previous| !self.previous_surfaces.transitions.contains(**previous))
                    .find_map(|previous| self.metadata.get(*previous).ok().cloned())
            });
        if handoff.rollback {
            commands.queue(HandoffErrorSpawn::from_handoff(
                stack, entity, handoff, intent, now,
            ));
            return;
        }
        if let Some((rollback_surface, fallback, rollback_previous)) =
            self.rollback
                .find_target(entity, stack, handoff, fallback.as_ref())
        {
            commands.queue(HandoffRollback {
                entity,
                stack,
                rollback_surface,
                fallback,
                rollback_previous,
                now,
            });
            return;
        }
        let restored = self.previous_surfaces.restore_previous(
            handoff,
            current.and_then(|current| crate::page_slot::CurrentOps(current).surface()),
            commands,
        );
        if restored {
            if let Some(fallback) = fallback {
                let surface =
                    current.and_then(|current| crate::page_slot::CurrentOps(current).surface());
                commands
                    .entity(stack)
                    .try_insert((fallback.clone(), Current::new(surface, fallback)));
            }
            commands
                .entity(stack)
                .try_remove::<(PageNavigation, Transition)>();
            commands
                .entity(entity)
                .try_remove::<SurfaceOpacity>()
                .try_despawn();
        } else {
            commands.queue(HandoffErrorSpawn::from_handoff(
                stack, entity, handoff, intent, now,
            ));
        }
    }
}

#[derive(SystemParam)]
struct HandoffCommit<'w, 's> {
    metadata: Query<'w, 's, &'static PageMetadata>,
    identities: Query<'w, 's, &'static PageIdentity>,
    histories: Query<'w, 's, &'static HostHistory>,
    history_observations: MessageWriter<'w, HostHistoryObserve>,
}

impl HandoffCommit<'_, '_> {
    #[allow(clippy::too_many_arguments)]
    fn commit(
        &mut self,
        entity: Entity,
        stack: Entity,
        handoff: &SurfaceHandoff,
        current: Option<&Current>,
        intent: Option<&PageMetadata>,
        commands: &mut Commands,
    ) {
        for previous in &handoff.previous {
            if let Ok(mut previous) = commands.get_entity(*previous) {
                previous
                    .try_insert((Visibility::Hidden, RetiredSurface))
                    .try_remove::<SurfaceOpacity>();
            }
        }
        if let Some(previous) =
            current.and_then(|current| crate::page_slot::CurrentOps(current).surface())
            && previous != entity
            && !handoff.previous.contains(&previous)
        {
            commands.entity(previous).try_remove::<SurfaceOpacity>();
        }
        let pending = intent
            .cloned()
            .or_else(|| self.metadata.get(entity).ok().cloned())
            .unwrap_or_default();
        commands
            .entity(stack)
            .try_insert((pending.clone(), Current::new(Some(entity), pending.clone())));
        commands.entity(stack).try_remove::<Transition>();
        match self.identities.get(entity) {
            Ok(identity) => {
                commands.entity(stack).try_insert(identity.clone());
            }
            Err(_) => {
                commands.entity(stack).try_remove::<PageIdentity>();
            }
        }
        if let Ok(mut current) = commands.get_entity(entity) {
            current
                .try_insert((
                    Visibility::Visible,
                    pending.clone(),
                    SurfaceInteractionRestore,
                ))
                .try_remove::<(
                    SurfaceHandoff,
                    SurfacePaintReady,
                    SurfaceTransitionReady,
                    SurfaceHandoffFailed,
                    SurfaceBlocked,
                    BinIpcBlocked,
                    PendingWebviewReveal,
                    SurfaceOpacity,
                    PageTransition,
                )>();
            commands.queue_silenced(command::trigger(PageActivated::new(entity)));
            if self.histories.get(stack).is_ok_and(|history| {
                !vmux_ecs::page::HostHistoryOps(history).showing(&pending.url, 0)
            }) {
                self.history_observations.write(HostHistoryObserve {
                    webview: stack,
                    url: pending.url.clone(),
                    top_line: 0,
                });
            }
        }
    }
}

struct HandoffRollback {
    entity: Entity,
    stack: Entity,
    rollback_surface: Entity,
    fallback: PageMetadata,
    rollback_previous: Vec<Entity>,
    now: Duration,
}

impl Command for HandoffRollback {
    type Out = ();

    fn apply(self, world: &mut World) {
        let rollback = PageOpenId::new();
        if let Ok(mut stack) = world.get_entity_mut(self.stack) {
            stack.insert((
                self.fallback.clone(),
                PageNavigation::new(rollback),
                Current::new(Some(self.rollback_surface), self.fallback.clone()),
            ));
            stack.remove::<Transition>();
        }
        if let Ok(mut surface) = world.get_entity_mut(self.rollback_surface) {
            surface
                .insert((
                    self.fallback,
                    Visibility::Visible,
                    SurfaceHandoff::rollback(self.rollback_previous, rollback, self.now),
                ))
                .remove::<(
                    SurfacePaintReady,
                    SurfacePresentationReady,
                    SurfaceTransitionReady,
                    SurfaceHandoffFailed,
                    PendingWebviewReveal,
                    RetiredSurface,
                    SurfaceBlocked,
                    BinIpcBlocked,
                    SurfaceOpacity,
                )>();
            world.trigger(UiInput {
                webview: self.rollback_surface,
                payload: PageReady {},
            });
            world.flush();
        }
        if self.rollback_surface != self.entity
            && let Ok(entity) = world.get_entity_mut(self.entity)
        {
            entity.despawn();
        }
    }
}

struct HandoffErrorSpawn {
    stack: Entity,
    previous: Vec<Entity>,
    failed_url: String,
    now: Duration,
}

impl HandoffErrorSpawn {
    fn from_handoff(
        stack: Entity,
        entity: Entity,
        handoff: &SurfaceHandoff,
        intent: Option<&PageMetadata>,
        now: Duration,
    ) -> Self {
        let failed_url = intent.map(|intent| intent.url.clone()).unwrap_or_default();
        let mut previous = vec![entity];
        for candidate in &handoff.previous {
            if !previous.contains(candidate) {
                previous.push(*candidate);
            }
        }
        Self {
            stack,
            previous,
            failed_url,
            now,
        }
    }
}

impl Command for HandoffErrorSpawn {
    type Out = ();

    fn apply(self, world: &mut World) {
        let navigation = PageOpenId::new();
        let title = i18n::translate(FAILED_TO_LOAD);
        for surface in &self.previous {
            if let Ok(mut surface) = world.get_entity_mut(*surface) {
                surface.insert(SurfaceBlocked);
            }
        }
        if let Ok(mut stack) = world.get_entity_mut(self.stack) {
            stack.insert(PageNavigation::new(navigation));
        }
        world
            .spawn((
                Browser::hosted_page(ErrorPage::url(), &title),
                ErrorPageData {
                    title_message_id: FAILED_TO_LOAD.to_string(),
                    message: String::new(),
                    url: self.failed_url.clone(),
                },
                SurfaceHandoff::new(self.previous, navigation, 0, self.now).with_error_fallback(),
                ChildOf(self.stack),
            ))
            .insert((
                Visibility::Hidden,
                PageMetadata {
                    url: self.failed_url,
                    title,
                    ..Default::default()
                },
            ));
    }
}

fn finish(
    handoffs: Query<(Entity, &SurfaceHandoff, &ChildOf)>,
    currents: Query<&Current>,
    page_transitions: Query<(Entity, &Transition)>,
    navigations: Query<&PageNavigation>,
    failure: HandoffFailure,
    mut commit: HandoffCommit,
    time: Res<Time>,
    mut commands: Commands,
) {
    let mut retained_by_current = HashSet::new();
    for (stack, transition) in &page_transitions {
        let current = navigations.get(stack).is_ok_and(|navigation| {
            vmux_ecs::PageNavigationOps(*navigation)
                .matches(crate::page_slot::TransitionOps(transition).request())
        });
        if !current {
            continue;
        }
        let incoming = crate::page_slot::TransitionOps(transition).incoming();
        retained_by_current.insert(incoming);
        if let Ok((_, handoff, _)) = handoffs.get(incoming) {
            retained_by_current.extend(handoff.previous.iter().copied());
        }
    }
    for (entity, handoff, parent) in &handoffs {
        let stack = parent.parent();
        let transition = page_transitions
            .get(stack)
            .ok()
            .map(|(_, transition)| transition);
        let handoff_ops = super::SurfaceHandoffOps(handoff);
        let slot_matches = transition.is_some_and(|transition| {
            crate::page_slot::TransitionOps(transition).matches(entity, handoff_ops.navigation())
        });
        let navigation_matches = navigations
            .get(stack)
            .is_ok_and(|navigation| handoff_ops.matches(navigation));
        if slot_matches && !navigation_matches {
            continue;
        }
        let is_current = slot_matches && navigation_matches;
        if !is_current {
            if retained_by_current.contains(&entity) {
                continue;
            }
            for previous in &handoff.previous {
                if retained_by_current.contains(previous) {
                    continue;
                }
                commands
                    .entity(*previous)
                    .try_insert(SurfaceInteractionRestore)
                    .try_remove::<(SurfaceBlocked, BinIpcBlocked)>();
            }
            commands.entity(entity).try_despawn();
            continue;
        }
        let Some(transition) = transition else {
            continue;
        };
        let current = currents.get(stack).ok();
        let intent = failure.metadata.get(stack).ok();
        if crate::page_slot::TransitionOps(transition).phase() == Phase::Failed {
            failure.handle(
                entity,
                stack,
                handoff,
                current,
                intent,
                time.elapsed(),
                &mut commands,
            );
            continue;
        }
        if crate::page_slot::TransitionOps(transition).phase() != Phase::Committed {
            continue;
        }
        commit.commit(entity, stack, handoff, current, intent, &mut commands);
    }
}
