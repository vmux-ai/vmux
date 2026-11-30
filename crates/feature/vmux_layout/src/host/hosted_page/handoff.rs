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

fn finish(
    handoffs: Query<(Entity, &SurfaceHandoff, &ChildOf)>,
    currents: Query<&Current>,
    page_transitions: Query<(Entity, &Transition)>,
    navigations: Query<&PageNavigation>,
    metadata: Query<&PageMetadata>,
    identities: Query<&PageIdentity>,
    histories: Query<&HostHistory>,
    previous_surfaces: PreviousSurfaces,
    time: Res<Time>,
    mut history_observations: MessageWriter<HostHistoryObserve>,
    mut commands: Commands,
) {
    let mut retained_by_current = HashSet::new();
    for (stack, transition) in &page_transitions {
        let current = navigations
            .get(stack)
            .is_ok_and(|navigation| navigation.matches(transition.request()));
        if !current {
            continue;
        }
        let incoming = transition.incoming();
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
        let slot_matches =
            transition.is_some_and(|transition| transition.matches(entity, handoff.navigation()));
        let navigation_matches = navigations
            .get(stack)
            .is_ok_and(|navigation| handoff.matches(navigation));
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
        let intent = metadata.get(stack).ok();
        if transition.phase() == Phase::Failed {
            handle_failed_handoff(
                entity,
                stack,
                handoff,
                current,
                intent,
                &handoffs,
                &metadata,
                &previous_surfaces,
                time.elapsed(),
                &mut commands,
            );
            continue;
        }
        if transition.phase() != Phase::Committed {
            continue;
        }
        commit_handoff(
            entity,
            stack,
            handoff,
            current,
            intent,
            &metadata,
            &identities,
            &histories,
            &mut history_observations,
            &mut commands,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_failed_handoff(
    entity: Entity,
    stack: Entity,
    handoff: &SurfaceHandoff,
    current: Option<&Current>,
    intent: Option<&PageMetadata>,
    handoffs: &Query<(Entity, &SurfaceHandoff, &ChildOf)>,
    metadata: &Query<&PageMetadata>,
    previous_surfaces: &PreviousSurfaces,
    now: Duration,
    commands: &mut Commands,
) {
    if handoff.error_fallback {
        previous_surfaces.restore_previous(handoff, current.and_then(Current::surface), commands);
        let mut stack_commands = commands.entity(stack);
        if let Some(current) = current {
            stack_commands.try_insert(current.metadata().clone());
        }
        stack_commands.try_remove::<(PageNavigation, Transition)>();
        commands
            .entity(entity)
            .try_remove::<SurfaceOpacity>()
            .try_despawn();
        return;
    }
    let fallback = current
        .map(|current| current.metadata().clone())
        .filter(|metadata| !metadata.url.is_empty())
        .or_else(|| {
            handoff
                .previous
                .iter()
                .filter(|previous| !previous_surfaces.transitions.contains(**previous))
                .find_map(|previous| metadata.get(*previous).ok().cloned())
        });
    if handoff.rollback {
        spawn_handoff_error(commands, stack, entity, handoff, intent, now);
        return;
    }
    if let Some((rollback_surface, fallback, rollback_previous)) =
        find_rollback_target(entity, stack, handoff, fallback.as_ref(), handoffs)
    {
        apply_handoff_rollback(
            commands,
            entity,
            stack,
            rollback_surface,
            fallback,
            rollback_previous,
            now,
        );
        return;
    }
    let restored =
        previous_surfaces.restore_previous(handoff, current.and_then(Current::surface), commands);
    if restored {
        if let Some(fallback) = fallback {
            let surface = current.and_then(Current::surface);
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
        spawn_handoff_error(commands, stack, entity, handoff, intent, now);
    }
}

fn spawn_handoff_error(
    commands: &mut Commands,
    stack: Entity,
    entity: Entity,
    handoff: &SurfaceHandoff,
    intent: Option<&PageMetadata>,
    now: Duration,
) {
    let failed_url = intent.map(|intent| intent.url.clone()).unwrap_or_default();
    let mut previous = vec![entity];
    for candidate in &handoff.previous {
        if !previous.contains(candidate) {
            previous.push(*candidate);
        }
    }
    spawn_error(commands, stack, previous, failed_url, now);
}

fn find_rollback_target(
    entity: Entity,
    stack: Entity,
    handoff: &SurfaceHandoff,
    fallback: Option<&PageMetadata>,
    handoffs: &Query<(Entity, &SurfaceHandoff, &ChildOf)>,
) -> Option<(Entity, PageMetadata, Vec<Entity>)> {
    if handoff.retain_visible() {
        return fallback
            .cloned()
            .map(|fallback| (entity, fallback, handoff.previous.clone()));
    }
    handoff.previous.iter().find_map(|previous| {
        let (_, previous_handoff, previous_parent) = handoffs.get(*previous).ok()?;
        if previous_parent.parent() != stack || !previous_handoff.retain_visible() {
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

fn apply_handoff_rollback(
    commands: &mut Commands,
    entity: Entity,
    stack: Entity,
    rollback_surface: Entity,
    fallback: PageMetadata,
    rollback_previous: Vec<Entity>,
    now: Duration,
) {
    let rollback = PageOpenId::new();
    commands.entity(stack).try_insert((
        fallback.clone(),
        PageNavigation::new(rollback),
        Current::new(Some(rollback_surface), fallback.clone()),
    ));
    commands.entity(stack).try_remove::<Transition>();
    commands
        .entity(rollback_surface)
        .try_insert((
            fallback,
            Visibility::Visible,
            SurfaceHandoff::rollback(rollback_previous, rollback, now),
        ))
        .try_remove::<(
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
    commands.queue_silenced(command::trigger(UiInput {
        webview: rollback_surface,
        payload: PageReady {},
    }));
    if rollback_surface != entity {
        commands.entity(entity).try_despawn();
    }
}

#[allow(clippy::too_many_arguments)]
fn commit_handoff(
    entity: Entity,
    stack: Entity,
    handoff: &SurfaceHandoff,
    current: Option<&Current>,
    intent: Option<&PageMetadata>,
    metadata: &Query<&PageMetadata>,
    identities: &Query<&PageIdentity>,
    histories: &Query<&HostHistory>,
    history_observations: &mut MessageWriter<HostHistoryObserve>,
    commands: &mut Commands,
) {
    for previous in &handoff.previous {
        if let Ok(mut previous) = commands.get_entity(*previous) {
            previous
                .try_insert((Visibility::Hidden, RetiredSurface))
                .try_remove::<SurfaceOpacity>();
        }
    }
    if let Some(previous) = current.and_then(Current::surface)
        && previous != entity
        && !handoff.previous.contains(&previous)
    {
        commands.entity(previous).try_remove::<SurfaceOpacity>();
    }
    let pending = intent
        .cloned()
        .or_else(|| metadata.get(entity).ok().cloned())
        .unwrap_or_default();
    commands
        .entity(stack)
        .try_insert((pending.clone(), Current::new(Some(entity), pending.clone())));
    commands.entity(stack).try_remove::<Transition>();
    match identities.get(entity) {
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
        if histories
            .get(stack)
            .is_ok_and(|history| !history.showing(&pending.url, 0))
        {
            history_observations.write(HostHistoryObserve {
                webview: stack,
                url: pending.url.clone(),
                top_line: 0,
            });
        }
    }
}

fn spawn_error(
    commands: &mut Commands,
    stack: Entity,
    previous: Vec<Entity>,
    failed_url: String,
    now: Duration,
) {
    let navigation = PageOpenId::new();
    let title = i18n::translate(FAILED_TO_LOAD);
    for surface in &previous {
        commands.entity(*surface).try_insert(SurfaceBlocked);
    }
    commands
        .entity(stack)
        .insert(PageNavigation::new(navigation));
    commands
        .spawn((
            Browser::hosted_page(ErrorPage::url(), &title),
            ErrorPageData {
                title_message_id: FAILED_TO_LOAD.to_string(),
                message: String::new(),
                url: failed_url.clone(),
            },
            SurfaceHandoff::new(previous, navigation, 0, now).with_error_fallback(),
            ChildOf(stack),
        ))
        .insert((
            Visibility::Hidden,
            PageMetadata {
                url: failed_url,
                title,
                ..Default::default()
            },
        ));
}
