use std::mem;

use bevy_app::prelude::*;
use bevy_ecs::archetype::ArchetypeId;
use bevy_ecs::entity::{EntityHashMap, EntityHashSet};
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_ecs::resource::IsResource;
use bevy_ecs::system::SystemChangeTick;
use bevy_ecs::world::EntityRef;
use bevy_time::prelude::*;
use vmux_api::{RouteMatch, RoutePattern};
use vmux_cef::prelude::HostWindow;
use vmux_contract::layout::surface::{LayoutCef, SurfaceHandoff};
use vmux_contract::layout::tab::Layer as PresentationLayer;
use vmux_ecs::page::HostsPage;
use vmux_ecs::{Dirty, PageMetadata};
use vmux_page::{PagePlacement, PageRegistration};

use super::native_focus::HostedSurface;
use crate::present::WindowFrameQueries;

pub(crate) struct PageDiscoveryPlugin;

impl Plugin for PageDiscoveryPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                begin_discovery,
                collect_candidates,
                discover_claims,
                refresh_handoff_timeouts,
            )
                .chain()
                .in_set(PageDiscoverySet),
        )
        .add_observer(mark_candidate_added::<HostsPage>)
        .add_observer(mark_candidate_removed::<HostsPage>)
        .add_observer(mark_candidate_added::<LayoutCef>)
        .add_observer(mark_candidate_removed::<LayoutCef>);
        if app
            .world_mut()
            .query::<&OpenScratch>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut()
                .spawn((Name::new("Page discovery"), OpenScratch::default()));
        }
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct PageDiscoverySet;

#[derive(Clone, Copy)]
pub(crate) struct PageClaim {
    registration: PageRegistration,
    archetype: ArchetypeId,
    instance_present: bool,
    host_window: Option<Entity>,
    priority: (u8, usize),
}

impl TryFrom<(EntityRef<'_>, &[PageRegistration], Option<Entity>)> for PageClaim {
    type Error = ();

    fn try_from(
        (entity, registrations, host_window): (EntityRef<'_>, &[PageRegistration], Option<Entity>),
    ) -> Result<Self, Self::Error> {
        let mut selected: Option<(PageRegistration, (u8, usize))> = None;
        for &registration in registrations {
            match registration.placement {
                PagePlacement::Layout => {
                    if !entity.contains::<LayoutCef>() {
                        continue;
                    }
                }
                PagePlacement::Pane | PagePlacement::Modal => {
                    if !entity.contains::<HostsPage>() || entity.contains::<LayoutCef>() {
                        continue;
                    }
                    let Some(metadata) = entity.get::<PageMetadata>() else {
                        continue;
                    };
                    let answered = match registration.claim {
                        Some(claim) => entity.contains_id(claim),
                        None => {
                            bool::from(RouteMatch(
                                RoutePattern::from((registration.url, registration.owns_subtree)),
                                &metadata.url,
                            )) || bool::from(RouteMatch(
                                RoutePattern::from((
                                    registration.document_url,
                                    registration.owns_subtree,
                                )),
                                &metadata.url,
                            ))
                        }
                    };
                    if !answered {
                        continue;
                    }
                }
            }
            let priority = match entity
                .get::<PageMetadata>()
                .map(|metadata| metadata.url.as_str())
            {
                None => (3, registration.url.len()),
                Some(url) if url == registration.url => (2, registration.url.len()),
                Some(url)
                    if bool::from(RouteMatch(
                        RoutePattern::from((registration.url, registration.owns_subtree)),
                        url,
                    )) || bool::from(RouteMatch(
                        RoutePattern::from((registration.document_url, registration.owns_subtree)),
                        url,
                    )) =>
                {
                    (1, registration.url.len())
                }
                Some(_) => (3, registration.url.len()),
            };
            if selected.is_none_or(|(_, current)| current < priority) {
                selected = Some((registration, priority));
            }
        }
        let (registration, priority) = selected.ok_or(())?;
        let instance_present = registration
            .instance_component
            .is_some_and(|component| entity.contains_id(component));
        Ok(Self {
            registration,
            archetype: entity.archetype().id(),
            instance_present,
            host_window,
            priority,
        })
    }
}

#[derive(Default)]
pub(crate) struct PageDiscovery {
    registrations: Vec<PageRegistration>,
    pub(crate) claims: EntityHashMap<PageClaim>,
    candidates: EntityHashSet,
    pub(crate) wanted: Vec<(Entity, PageRegistration, (u8, usize), bool)>,
    pub(crate) released: Vec<Entity>,
    pub(crate) retry: EntityHashSet,
}

#[derive(Component, Default)]
pub(crate) struct OpenScratch {
    initialized: bool,
    full_scan: bool,
    force_all: bool,
    pub(crate) reported_waiting: bool,
    pub(crate) generations: u64,
    pub(crate) discovery: PageDiscovery,
    page_candidates: Vec<Entity>,
    tree: Vec<Entity>,
    seen: EntityHashSet,
    forced: EntityHashSet,
    current_active: EntityHashSet,
    pub(crate) active_waiting: EntityHashSet,
}

fn mark_candidate_added<C: Component>(event: On<Add<C>>, mut commands: Commands) {
    commands
        .entity(event.entity)
        .try_insert(Dirty::<PageRegistration>::default());
}

fn mark_candidate_removed<C: Component>(event: On<Remove<C>>, mut commands: Commands) {
    commands
        .entity(event.entity)
        .try_insert(Dirty::<PageRegistration>::default());
}

fn begin_discovery(
    registrations: Query<Ref<PageRegistration>>,
    presentations: Query<(), Changed<PresentationLayer>>,
    mut removed_registrations: RemovedComponents<PageRegistration>,
    mut removed_host_windows: RemovedComponents<HostWindow>,
    mut removed_parents: RemovedComponents<ChildOf>,
    mut scratch: Single<&mut OpenScratch>,
) {
    let OpenScratch {
        initialized,
        full_scan,
        force_all,
        discovery,
        page_candidates,
        tree,
        seen,
        forced,
        current_active,
        ..
    } = &mut **scratch;
    let registration_removed = removed_registrations.read().count() > 0;
    let registrations_changed = !*initialized
        || registrations
            .iter()
            .any(|registration| registration.is_changed())
        || registration_removed;
    if registrations_changed {
        discovery.registrations.clear();
        discovery
            .registrations
            .extend(registrations.iter().map(|value| *value));
        discovery.claims.clear();
    }
    let presentation_changed = presentations.iter().next().is_some();
    let host_tree_removed =
        removed_host_windows.read().count() > 0 || removed_parents.read().count() > 0;
    *full_scan =
        !*initialized || registrations_changed || presentation_changed || host_tree_removed;
    *force_all = presentation_changed || host_tree_removed;
    *initialized = true;
    discovery.wanted.clear();
    discovery.released.clear();
    page_candidates.clear();
    tree.clear();
    seen.clear();
    forced.clear();
    current_active.clear();
}

fn collect_candidates(
    mut state: ParamSet<(
        Query<EntityRef, (Without<IsResource>, Without<OpenScratch>)>,
        Query<
            Entity,
            (
                Or<(With<HostsPage>, With<LayoutCef>)>,
                Without<IsResource>,
                Without<OpenScratch>,
            ),
        >,
        Query<Entity, Or<(Changed<PageMetadata>, Changed<SurfaceHandoff>)>>,
    )>,
    host_tree: Query<Entity, Or<(Changed<HostWindow>, Changed<ChildOf>)>>,
    dirty: Query<Entity, With<Dirty<PageRegistration>>>,
    mut removed_hosted: RemovedComponents<HostsPage>,
    mut removed_layout: RemovedComponents<LayoutCef>,
    mut scratch: Single<&mut OpenScratch>,
    mut commands: Commands,
) {
    let OpenScratch {
        full_scan,
        force_all,
        discovery,
        page_candidates,
        tree,
        forced,
        ..
    } = &mut **scratch;
    tree.extend(host_tree.iter());
    if !tree.is_empty() {
        let entities = state.p0();
        while let Some(entity) = tree.pop() {
            if discovery.candidates.contains(&entity) {
                page_candidates.push(entity);
                forced.insert(entity);
            }
            let Ok(entity) = entities.get(entity) else {
                continue;
            };
            if let Some(children) = entity.get::<Children>() {
                tree.extend(children.iter());
            }
        }
    }
    if *full_scan {
        let candidates = state.p1();
        page_candidates.extend(candidates.iter());
        if *force_all {
            forced.extend(page_candidates.iter().copied());
        }
    } else {
        page_candidates.extend(discovery.retry.drain());
        page_candidates.extend(state.p2().iter());
        page_candidates.extend(dirty.iter());
    }
    page_candidates.extend(removed_hosted.read());
    page_candidates.extend(removed_layout.read());
    for entity in dirty.iter() {
        if let Ok(mut entity) = commands.get_entity(entity) {
            entity.try_remove::<Dirty<PageRegistration>>();
        }
    }
}

fn discover_claims(
    entities: Query<EntityRef, (Without<IsResource>, Without<OpenScratch>)>,
    ticks: SystemChangeTick,
    frame_queries: WindowFrameQueries,
    mut scratch: Single<&mut OpenScratch>,
) {
    if scratch.page_candidates.is_empty() {
        return;
    }
    let OpenScratch {
        full_scan,
        discovery,
        page_candidates,
        seen,
        forced,
        current_active,
        active_waiting,
        ..
    } = &mut **scratch;
    let full_scan = *full_scan;
    let (last_run, this_run) = (ticks.last_run(), ticks.this_run());
    for &entity in page_candidates.iter() {
        if seen.contains(&entity) {
            continue;
        }
        let Some(candidate) = entities
            .get(entity)
            .ok()
            .filter(|c| c.contains::<HostsPage>() || c.contains::<LayoutCef>())
        else {
            discovery.claims.remove(&entity);
            discovery.candidates.remove(&entity);
            active_waiting.remove(&entity);
            continue;
        };
        seen.insert(entity);
        discovery.candidates.insert(entity);
        if matches!(
            frame_queries.presentation(entity),
            PresentationLayer::Current | PresentationLayer::Incoming
        ) {
            current_active.insert(entity);
        }
        let mut host_window = None;
        let mut current = entity;
        while let Ok(item) = entities.get(current) {
            if let Some(host) = item.get::<HostWindow>() {
                host_window = Some(host.0);
                break;
            }
            let Some(parent) = item.get::<ChildOf>().map(Relationship::get) else {
                break;
            };
            current = parent;
        }
        let unchanged = !forced.contains(&entity)
            && !candidate
                .get_ref::<PageMetadata>()
                .is_some_and(|m| m.is_changed())
            && !candidate
                .get_ref::<SurfaceHandoff>()
                .is_some_and(|h| h.is_changed())
            && discovery.claims.get(&entity).is_some_and(|claim| {
                claim.archetype == candidate.archetype().id()
                    && !(claim.registration.instance_reactive
                        && claim
                            .registration
                            .instance_component
                            .and_then(|c| candidate.get_change_ticks_by_id(c))
                            .is_some_and(|t| t.is_changed(last_run, this_run)))
            });
        if unchanged {
            continue;
        }
        let previous = discovery.claims.get(&entity).copied();
        if let Ok(claim) =
            PageClaim::try_from((candidate, discovery.registrations.as_slice(), host_window))
        {
            let changed = previous.is_none_or(|prev| {
                (prev.registration.id, prev.registration.placement)
                    != (claim.registration.id, claim.registration.placement)
                    || prev.instance_present != claim.instance_present
                    || prev.host_window != claim.host_window
            });
            discovery.claims.insert(entity, claim);
            discovery
                .wanted
                .push((entity, claim.registration, claim.priority, changed));
        } else {
            discovery.claims.remove(&entity);
            if candidate.contains::<HostedSurface>() {
                discovery.released.push(entity);
            }
        }
    }
    if full_scan {
        discovery.claims.retain(|entity, _| seen.contains(entity));
        discovery.candidates.clone_from(seen);
    }
}

fn refresh_handoff_timeouts(
    mut handoffs: Query<&mut SurfaceHandoff>,
    time: Res<Time>,
    mut scratch: Single<&mut OpenScratch>,
) {
    if scratch.page_candidates.is_empty() {
        return;
    }
    let OpenScratch {
        full_scan,
        discovery,
        seen,
        current_active,
        active_waiting,
        ..
    } = &mut **scratch;
    let now = Time::elapsed(&time);
    for (entity, _, _, _) in &discovery.wanted {
        let active = current_active.contains(entity);
        let newly_active = active && !active_waiting.contains(entity);
        let Ok(mut handoff) = handoffs.get_mut(*entity) else {
            continue;
        };
        let timed_out = now >= handoff.started_at.saturating_add(SurfaceHandoff::TIMEOUT);
        if !handoff.navigation_started && (newly_active || !active && timed_out) {
            handoff.started_at = now;
        }
    }
    if *full_scan {
        mem::swap(active_waiting, current_active);
    } else {
        for entity in seen.iter().copied() {
            if current_active.contains(&entity) {
                active_waiting.insert(entity);
            } else {
                active_waiting.remove(&entity);
            }
        }
    }
}
