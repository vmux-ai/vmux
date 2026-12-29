use std::collections::HashSet;
use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ApplyDeferred;
use bevy_ecs::system::{SystemParam, command};
use bevy_time::prelude::*;
use vmux_api::error::{ErrorPageData, FAILED_TO_LOAD};
use vmux_cef::prelude::BinIpcBlocked;
use vmux_contract::PageNavigation;
use vmux_ecs::page::{HostHistory, HostHistoryObserve, PageActivated};
use vmux_ecs::{PageIdentity, PageMetadata, PageOpenId, PageTransition};
use vmux_flex::prelude::Visibility;
use vmux_ui::i18n;

use crate::cef::HostedPageBundle;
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
struct HandoffFailure<'w, 's> {
    metadata: Query<'w, 's, &'static PageMetadata>,
    transitions: Query<'w, 's, (), With<PageTransition>>,
    handoffs: Query<'w, 's, (Entity, &'static SurfaceHandoff, &'static ChildOf)>,
}

impl HandoffFailure<'_, '_> {
    fn restore_previous(
        &self,
        handoff: &SurfaceHandoff,
        current: Option<Entity>,
        commands: &mut Commands,
    ) -> bool {
        let mut restored = false;
        for &previous in &handoff.previous {
            if self.transitions.contains(previous) {
                if current != Some(previous) {
                    commands.entity(previous).try_despawn();
                }
                continue;
            }
            if let Ok(mut entity) = commands.get_entity(previous) {
                entity
                    .try_insert((Visibility::Visible, SurfaceInteractionRestore))
                    .try_remove::<(RetiredSurface, SurfaceBlocked, BinIpcBlocked)>();
                restored = true;
            }
        }
        restored
    }

    fn rollback_target(
        &self,
        entity: Entity,
        stack: Entity,
        handoff: &SurfaceHandoff,
        fallback: Option<&PageMetadata>,
    ) -> Option<(Entity, PageMetadata, Vec<Entity>)> {
        if handoff.retain_visible {
            return fallback
                .cloned()
                .map(|fallback| (entity, fallback, handoff.previous.clone()));
        }
        for &previous in &handoff.previous {
            let Ok((_, prev_handoff, prev_parent)) = self.handoffs.get(previous) else {
                continue;
            };
            if prev_parent.parent() != stack || !prev_handoff.retain_visible {
                continue;
            }
            let Some(fallback) = prev_handoff.fallback.clone() else {
                continue;
            };
            let mut rollback_previous: Vec<Entity> = handoff
                .previous
                .iter()
                .copied()
                .filter(|&candidate| candidate != previous)
                .collect();
            for &candidate in &prev_handoff.previous {
                if candidate != previous && !rollback_previous.contains(&candidate) {
                    rollback_previous.push(candidate);
                }
            }
            return Some((previous, fallback, rollback_previous));
        }
        None
    }

    fn fallback(
        &self,
        handoff: &SurfaceHandoff,
        current: Option<&Current>,
    ) -> Option<PageMetadata> {
        current
            .map(|c| c.metadata.clone())
            .filter(|m| !m.url.is_empty())
            .or_else(|| {
                handoff
                    .previous
                    .iter()
                    .filter(|p| !self.transitions.contains(**p))
                    .find_map(|p| self.metadata.get(*p).ok().cloned())
            })
    }
}

struct ClearFailedHandoff(Entity, Entity, Option<PageMetadata>, Option<Entity>, bool);

impl Command for ClearFailedHandoff {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Self(stack, entity, fallback, current_surface, update_current) = self;
        if let Ok(mut stack) = world.get_entity_mut(stack) {
            if let Some(fallback) = fallback {
                if update_current {
                    stack.insert((
                        fallback.clone(),
                        Current {
                            surface: current_surface,
                            metadata: fallback,
                        },
                    ));
                } else {
                    stack.insert(fallback);
                }
            }
            stack.remove::<(PageNavigation, Transition)>();
        }
        if let Ok(mut entity) = world.get_entity_mut(entity) {
            entity.remove::<SurfaceOpacity>();
            entity.despawn();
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
        if let Some(previous) = current.and_then(|current| current.surface)
            && previous != entity
            && !handoff.previous.contains(&previous)
        {
            commands.entity(previous).try_remove::<SurfaceOpacity>();
        }
        let pending = intent
            .cloned()
            .or_else(|| self.metadata.get(entity).ok().cloned())
            .unwrap_or_default();
        commands.entity(stack).try_insert((
            pending.clone(),
            Current {
                surface: Some(entity),
                metadata: pending.clone(),
            },
        ));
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
                !history
                    .entries
                    .get(history.cursor)
                    .is_some_and(|entry| entry.url == pending.url && entry.top_line == 0)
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
                PageNavigation(rollback),
                Current {
                    surface: Some(self.rollback_surface),
                    metadata: self.fallback.clone(),
                },
            ));
            stack.remove::<Transition>();
        }
        if let Ok(mut surface) = world.get_entity_mut(self.rollback_surface) {
            surface
                .insert((
                    self.fallback,
                    Visibility::Visible,
                    SurfaceHandoff {
                        retain_visible: true,
                        rollback: true,
                        ..SurfaceHandoff::from((self.rollback_previous, rollback, 0, self.now))
                    },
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
            world.trigger(vmux_ecs::UiPageReady {
                page: self.rollback_surface,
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

impl
    From<(
        Entity,
        Entity,
        &SurfaceHandoff,
        Option<&PageMetadata>,
        Duration,
    )> for HandoffErrorSpawn
{
    fn from(
        (stack, entity, handoff, intent, now): (
            Entity,
            Entity,
            &SurfaceHandoff,
            Option<&PageMetadata>,
            Duration,
        ),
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
            stack.insert(PageNavigation(navigation));
        }
        world
            .spawn((
                HostedPageBundle::from((ErrorPage::url(), &title)),
                ErrorPageData {
                    title_message_id: FAILED_TO_LOAD.to_string(),
                    message: String::new(),
                    url: self.failed_url.clone(),
                },
                SurfaceHandoff {
                    error_fallback: true,
                    ..SurfaceHandoff::from((self.previous, navigation, 0, self.now))
                },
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
    handoffs: Populated<(Entity, &SurfaceHandoff, &ChildOf)>,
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
        let current = navigations
            .get(stack)
            .is_ok_and(|navigation| navigation.0 == transition.request);
        if !current {
            continue;
        }
        let incoming = transition.incoming;
        retained_by_current.insert(incoming);
        if let Ok((_, handoff, _)) = handoffs.get(incoming) {
            retained_by_current.extend(handoff.previous.iter().copied());
        }
    }
    for (entity, handoff, parent) in &handoffs {
        let stack = parent.parent();
        let transition = page_transitions.get(stack).ok().map(|(_, t)| t);
        let slot_matches =
            transition.is_some_and(|t| t.incoming == entity && t.request == handoff.navigation);
        let navigation_matches = navigations
            .get(stack)
            .is_ok_and(|n| n.0 == handoff.navigation);
        if slot_matches && !navigation_matches {
            continue;
        }
        if !(slot_matches && navigation_matches) {
            if !retained_by_current.contains(&entity) {
                for previous in &handoff.previous {
                    if !retained_by_current.contains(previous) {
                        commands
                            .entity(*previous)
                            .try_insert(SurfaceInteractionRestore)
                            .try_remove::<(SurfaceBlocked, BinIpcBlocked)>();
                    }
                }
                commands.entity(entity).try_despawn();
            }
            continue;
        }
        let Some(transition) = transition else {
            continue;
        };
        let current = currents.get(stack).ok();
        let intent = failure.metadata.get(stack).ok();
        if transition.phase == Phase::Failed {
            let now = time.elapsed();
            let current_surface = current.and_then(|c| c.surface);
            if handoff.error_fallback {
                failure.restore_previous(handoff, current_surface, &mut commands);
                commands.queue(ClearFailedHandoff(
                    stack,
                    entity,
                    current.map(|c| c.metadata.clone()),
                    current_surface,
                    false,
                ));
                continue;
            }
            let fallback = failure.fallback(handoff, current);
            if !handoff.rollback
                && let Some((rollback_surface, fallback, rollback_previous)) =
                    failure.rollback_target(entity, stack, handoff, fallback.as_ref())
            {
                commands.queue(HandoffRollback {
                    entity,
                    stack,
                    rollback_surface,
                    fallback,
                    rollback_previous,
                    now,
                });
            } else if !handoff.rollback
                && failure.restore_previous(handoff, current_surface, &mut commands)
            {
                commands.queue(ClearFailedHandoff(
                    stack,
                    entity,
                    fallback,
                    current_surface,
                    true,
                ));
            } else {
                commands.queue(HandoffErrorSpawn::from((
                    stack, entity, handoff, intent, now,
                )));
            }
            continue;
        }
        if transition.phase == Phase::Committed {
            commit.commit(entity, stack, handoff, current, intent, &mut commands);
        }
    }
}
