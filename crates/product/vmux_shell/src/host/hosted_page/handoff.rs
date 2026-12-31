use std::collections::HashSet;
use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ApplyDeferred;
use bevy_ecs::system::command;
use bevy_time::prelude::*;
use vmux_api::error::{ErrorPageData, FAILED_TO_LOAD};
use vmux_cef::prelude::BinIpcBlocked;
use vmux_contract::PageNavigation;
use vmux_ecs::page::{HostHistory, HostHistoryObserve, PageActivated};
use vmux_ecs::{PageIdentity, PageMetadata, PageOpenId, PageTransition, UiPageReady};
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
            (prune_stale, fail, commit)
                .chain()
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
            world.trigger(UiPageReady {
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

fn prune_stale(
    handoffs: Populated<(Entity, &SurfaceHandoff, &ChildOf)>,
    page_transitions: Query<(Entity, &Transition)>,
    navigations: Query<&PageNavigation>,
    mut commands: Commands,
) {
    let mut retained_by_current = HashSet::new();
    for (stack, transition) in &page_transitions {
        if !navigations
            .get(stack)
            .is_ok_and(|navigation| navigation.0 == transition.request)
        {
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
        let slot_matches = page_transitions
            .get(stack)
            .is_ok_and(|(_, t)| t.incoming == entity && t.request == handoff.navigation);
        if slot_matches || retained_by_current.contains(&entity) {
            continue;
        }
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
}

struct FailHandoffRestore {
    entity: Entity,
    stack: Entity,
    previous: Vec<Entity>,
    rollback: bool,
    error_fallback: bool,
    current_surface: Option<Entity>,
    fallback: Option<PageMetadata>,
    failed_url: String,
    now: Duration,
}

impl Command for FailHandoffRestore {
    type Out = ();

    fn apply(self, world: &mut World) {
        let mut restored = false;
        if self.error_fallback || !self.rollback {
            for &previous in &self.previous {
                if world.get::<PageTransition>(previous).is_some() {
                    if self.current_surface != Some(previous)
                        && let Ok(entity) = world.get_entity_mut(previous)
                    {
                        entity.despawn();
                    }
                    continue;
                }
                if let Ok(mut target) = world.get_entity_mut(previous) {
                    target
                        .insert((Visibility::Visible, SurfaceInteractionRestore))
                        .remove::<(RetiredSurface, SurfaceBlocked, BinIpcBlocked)>();
                    restored = true;
                }
            }
        }
        if self.error_fallback {
            ClearFailedHandoff(
                self.stack,
                self.entity,
                self.fallback,
                self.current_surface,
                false,
            )
            .apply(world);
        } else if restored {
            ClearFailedHandoff(
                self.stack,
                self.entity,
                self.fallback,
                self.current_surface,
                true,
            )
            .apply(world);
        } else {
            let mut previous = vec![self.entity];
            for candidate in self.previous {
                if !previous.contains(&candidate) {
                    previous.push(candidate);
                }
            }
            HandoffErrorSpawn {
                stack: self.stack,
                previous,
                failed_url: self.failed_url,
                now: self.now,
            }
            .apply(world);
        }
    }
}

fn fail(
    handoffs: Populated<(Entity, &SurfaceHandoff, &ChildOf)>,
    stacks: Query<(
        &Transition,
        &PageNavigation,
        Option<&Current>,
        Option<&PageMetadata>,
    )>,
    surfaces: Query<(
        Option<&PageMetadata>,
        Has<PageTransition>,
        Option<(&SurfaceHandoff, &ChildOf)>,
    )>,
    time: Res<Time>,
    mut commands: Commands,
) {
    let now = time.elapsed();
    for (entity, handoff, parent) in &handoffs {
        let stack = parent.parent();
        let Ok((transition, navigation, current, intent)) = stacks.get(stack) else {
            continue;
        };
        if transition.incoming != entity
            || transition.request != handoff.navigation
            || navigation.0 != handoff.navigation
            || transition.phase != Phase::Failed
        {
            continue;
        }
        let current_surface = current.and_then(|c| c.surface);
        if handoff.error_fallback {
            commands.queue(FailHandoffRestore {
                entity,
                stack,
                previous: handoff.previous.clone(),
                rollback: false,
                error_fallback: true,
                current_surface,
                fallback: current.map(|c| c.metadata.clone()),
                failed_url: String::new(),
                now,
            });
            continue;
        }
        let fallback = current
            .map(|c| c.metadata.clone())
            .filter(|m| !m.url.is_empty())
            .or_else(|| {
                handoff.previous.iter().find_map(|p| {
                    let (meta, is_transition, _) = surfaces.get(*p).ok()?;
                    (!is_transition).then_some(meta?).cloned()
                })
            });
        let rollback = if handoff.rollback {
            None
        } else if handoff.retain_visible {
            fallback
                .clone()
                .map(|fallback| (entity, fallback, handoff.previous.clone()))
        } else {
            handoff.previous.iter().copied().find_map(|previous| {
                let (_, _, Some((prev_handoff, prev_parent))) = surfaces.get(previous).ok()? else {
                    return None;
                };
                if prev_parent.parent() != stack || !prev_handoff.retain_visible {
                    return None;
                }
                let fallback = prev_handoff.fallback.clone()?;
                let mut prev_list: Vec<Entity> = handoff
                    .previous
                    .iter()
                    .copied()
                    .filter(|&c| c != previous)
                    .collect();
                for &c in &prev_handoff.previous {
                    if c != previous && !prev_list.contains(&c) {
                        prev_list.push(c);
                    }
                }
                Some((previous, fallback, prev_list))
            })
        };
        if let Some((rollback_surface, fallback, rollback_previous)) = rollback {
            commands.queue(HandoffRollback {
                entity,
                stack,
                rollback_surface,
                fallback,
                rollback_previous,
                now,
            });
            continue;
        }
        commands.queue(FailHandoffRestore {
            entity,
            stack,
            previous: handoff.previous.clone(),
            rollback: handoff.rollback,
            error_fallback: false,
            current_surface,
            fallback,
            failed_url: intent.map(|i| i.url.clone()).unwrap_or_default(),
            now,
        });
    }
}

fn commit(
    handoffs: Populated<(Entity, &SurfaceHandoff, &ChildOf)>,
    stacks: Query<(
        &Transition,
        &PageNavigation,
        Option<&Current>,
        Option<&PageMetadata>,
        Option<&HostHistory>,
    )>,
    surfaces: Query<(Option<&PageMetadata>, Option<&PageIdentity>)>,
    mut history_observations: MessageWriter<HostHistoryObserve>,
    mut commands: Commands,
) {
    for (entity, handoff, parent) in &handoffs {
        let stack = parent.parent();
        let Ok((transition, navigation, current, intent, history)) = stacks.get(stack) else {
            continue;
        };
        if transition.incoming != entity
            || transition.request != handoff.navigation
            || navigation.0 != handoff.navigation
            || transition.phase != Phase::Committed
        {
            continue;
        }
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
        let surface = surfaces.get(entity).ok();
        let pending = intent
            .cloned()
            .or_else(|| surface.and_then(|(meta, _)| meta.cloned()))
            .unwrap_or_default();
        commands.entity(stack).try_insert((
            pending.clone(),
            Current {
                surface: Some(entity),
                metadata: pending.clone(),
            },
        ));
        commands.entity(stack).try_remove::<Transition>();
        match surface.and_then(|(_, identity)| identity) {
            Some(identity) => {
                commands.entity(stack).try_insert(identity.clone());
            }
            None => {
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
            if history.is_some_and(|history| {
                !history
                    .entries
                    .get(history.cursor)
                    .is_some_and(|entry| entry.url == pending.url && entry.top_line == 0)
            }) {
                history_observations.write(HostHistoryObserve {
                    webview: stack,
                    url: pending.url.clone(),
                    top_line: 0,
                });
            }
        }
    }
}
