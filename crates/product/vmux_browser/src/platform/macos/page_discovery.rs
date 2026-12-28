use bevy_app::prelude::*;
use bevy_ecs::archetype::ArchetypeId;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_ecs::world::EntityRef;
use bevy_time::prelude::*;
use vmux_api::RoutePattern;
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
        app.add_systems(Update, discover_claims.in_set(PageDiscoverySet))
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
}

impl PageClaim {
    fn priority(entity: EntityRef<'_>, registration: PageRegistration) -> Option<(u8, usize)> {
        match registration.placement {
            PagePlacement::Layout => {
                if !entity.contains::<LayoutCef>() {
                    return None;
                }
            }
            PagePlacement::Pane | PagePlacement::Modal => {
                if !entity.contains::<HostsPage>() || entity.contains::<LayoutCef>() {
                    return None;
                }
                let metadata = entity.get::<PageMetadata>()?;
                let answered = match registration.claim {
                    Some(claim) => entity.contains_id(claim),
                    None => {
                        RoutePattern::new(registration.url, registration.owns_subtree)
                            .matches(&metadata.url)
                            || RoutePattern::new(
                                registration.document_url,
                                registration.owns_subtree,
                            )
                            .matches(&metadata.url)
                    }
                };
                if !answered {
                    return None;
                }
            }
        }
        let Some(url) = entity
            .get::<PageMetadata>()
            .map(|metadata| metadata.url.as_str())
        else {
            return Some((3, registration.url.len()));
        };
        if url == registration.url {
            return Some((2, registration.url.len()));
        }
        if RoutePattern::new(registration.url, registration.owns_subtree).matches(url)
            || RoutePattern::new(registration.document_url, registration.owns_subtree).matches(url)
        {
            return Some((1, registration.url.len()));
        }
        Some((3, registration.url.len()))
    }
}

#[derive(Default)]
pub(crate) struct PageDiscovery {
    registrations: Vec<PageRegistration>,
    claims: bevy_ecs::entity::EntityHashMap<PageClaim>,
    candidates: bevy_ecs::entity::EntityHashSet,
    pub(crate) wanted: Vec<(Entity, PageRegistration, (u8, usize), bool)>,
    pub(crate) released: Vec<Entity>,
    retry: bevy_ecs::entity::EntityHashSet,
}

impl PageDiscovery {
    fn refresh_registrations(&mut self, registrations: impl Iterator<Item = PageRegistration>) {
        self.registrations.clear();
        self.registrations.extend(registrations);
        self.claims.clear();
    }

    pub(crate) fn retry(&mut self, entity: Entity) {
        self.claims.remove(&entity);
        self.retry.insert(entity);
    }

    fn claim(
        &mut self,
        candidate: EntityRef<'_>,
        host_window: Option<Entity>,
        force: bool,
        last_run: bevy_ecs::change_detection::Tick,
        this_run: bevy_ecs::change_detection::Tick,
    ) -> Option<(PageRegistration, (u8, usize), bool)> {
        let entity = candidate.id();
        let archetype = candidate.archetype().id();
        let metadata_changed = candidate
            .get_ref::<PageMetadata>()
            .is_some_and(|metadata| metadata.is_changed());
        let handoff_changed = candidate
            .get_ref::<SurfaceHandoff>()
            .is_some_and(|handoff| handoff.is_changed());
        if !force
            && !metadata_changed
            && !handoff_changed
            && let Some(claim) = self.claims.get(&entity)
            && claim.archetype == archetype
            && !(claim.registration.instance_reactive
                && claim
                    .registration
                    .instance_component
                    .and_then(|component| candidate.get_change_ticks_by_id(component))
                    .is_some_and(|ticks| ticks.is_changed(last_run, this_run)))
        {
            return None;
        }
        let previous = self.claims.get(&entity).copied();
        let mut selected = None;
        for registration in &self.registrations {
            let Some(priority) = PageClaim::priority(candidate, *registration) else {
                continue;
            };
            if selected
                .as_ref()
                .is_none_or(|(_, current)| *current < priority)
            {
                selected = Some((*registration, priority));
            }
        }
        match selected {
            Some((registration, priority)) => {
                let instance_present = registration
                    .instance_component
                    .is_some_and(|component| candidate.contains_id(component));
                let changed = previous.is_none_or(|claim| {
                    (claim.registration.id, claim.registration.placement)
                        != (registration.id, registration.placement)
                        || claim.instance_present != instance_present
                        || claim.host_window != host_window
                });
                self.claims.insert(
                    entity,
                    PageClaim {
                        registration,
                        archetype,
                        instance_present,
                        host_window,
                    },
                );
                return Some((registration, priority, changed));
            }
            None => {
                self.claims.remove(&entity);
            }
        }
        None
    }
}

#[derive(Component, Default)]
pub(crate) struct OpenScratch {
    initialized: bool,
    pub(crate) reported_waiting: bool,
    pub(crate) generations: u64,
    pub(crate) discovery: PageDiscovery,
    page_candidates: Vec<Entity>,
    tree: Vec<Entity>,
    seen: bevy_ecs::entity::EntityHashSet,
    forced: bevy_ecs::entity::EntityHashSet,
    current_active: bevy_ecs::entity::EntityHashSet,
    pub(crate) active_waiting: bevy_ecs::entity::EntityHashSet,
}

#[derive(bevy_ecs::system::SystemParam)]
struct OpenChanges<'w, 's> {
    registrations: Query<'w, 's, Ref<'static, PageRegistration>>,
    host_tree: Query<'w, 's, Entity, Or<(Changed<HostWindow>, Changed<ChildOf>)>>,
    presentations: Query<'w, 's, (), Changed<PresentationLayer>>,
    dirty: Query<'w, 's, Entity, With<Dirty<PageRegistration>>>,
    removed_registrations: RemovedComponents<'w, 's, PageRegistration>,
    removed_host_windows: RemovedComponents<'w, 's, HostWindow>,
    removed_parents: RemovedComponents<'w, 's, ChildOf>,
    removed_hosted: RemovedComponents<'w, 's, HostsPage>,
    removed_layout: RemovedComponents<'w, 's, LayoutCef>,
    ticks: bevy_ecs::system::SystemChangeTick,
}

fn mark_candidate_added<C: Component>(event: On<Add<C>>, mut commands: Commands) {
    commands
        .entity(event.entity)
        .try_insert(Dirty::<PageRegistration>::new());
}

fn mark_candidate_removed<C: Component>(event: On<Remove<C>>, mut commands: Commands) {
    commands
        .entity(event.entity)
        .try_insert(Dirty::<PageRegistration>::new());
}

fn discover_claims(
    mut state: ParamSet<(
        Query<
            EntityRef,
            (
                Without<bevy_ecs::resource::IsResource>,
                Without<OpenScratch>,
            ),
        >,
        Query<&mut SurfaceHandoff>,
        Query<
            EntityRef,
            (
                Or<(With<HostsPage>, With<LayoutCef>)>,
                Without<bevy_ecs::resource::IsResource>,
                Without<OpenScratch>,
            ),
        >,
        Query<Entity, Or<(Changed<PageMetadata>, Changed<SurfaceHandoff>)>>,
    )>,
    mut changes: OpenChanges,
    frame_queries: WindowFrameQueries,
    time: Res<Time>,
    mut scratch: Single<&mut OpenScratch>,
    mut commands: Commands,
) {
    let full_scan = changes.collect_candidates(&mut state, &mut scratch, &mut commands);
    if scratch.page_candidates.is_empty() {
        return;
    }
    let OpenScratch {
        discovery,
        page_candidates,
        seen,
        forced,
        current_active,
        active_waiting,
        ..
    } = &mut **scratch;
    let (last_run, this_run) = (changes.ticks.last_run(), changes.ticks.this_run());
    {
        let entities = state.p0();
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
            let claimed = discovery.claim(
                candidate,
                host_window,
                forced.contains(&entity),
                last_run,
                this_run,
            );
            if let Some((registration, priority, changed)) = claimed {
                discovery
                    .wanted
                    .push((entity, registration, priority, changed));
            } else if !discovery.claims.contains_key(&entity)
                && candidate.contains::<HostedSurface>()
            {
                discovery.released.push(entity);
            }
        }
    }
    if full_scan {
        discovery.claims.retain(|entity, _| seen.contains(entity));
        discovery.candidates.clone_from(seen);
    }
    let now = Time::elapsed(&time);
    {
        let mut handoffs = state.p1();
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
    }
    if full_scan {
        std::mem::swap(active_waiting, current_active);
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

impl OpenChanges<'_, '_> {
    fn collect_candidates(
        &mut self,
        state: &mut ParamSet<(
            Query<
                EntityRef,
                (
                    Without<bevy_ecs::resource::IsResource>,
                    Without<OpenScratch>,
                ),
            >,
            Query<&mut SurfaceHandoff>,
            Query<
                EntityRef,
                (
                    Or<(With<HostsPage>, With<LayoutCef>)>,
                    Without<bevy_ecs::resource::IsResource>,
                    Without<OpenScratch>,
                ),
            >,
            Query<Entity, Or<(Changed<PageMetadata>, Changed<SurfaceHandoff>)>>,
        )>,
        scratch: &mut OpenScratch,
        commands: &mut Commands,
    ) -> bool {
        let OpenScratch {
            initialized,
            discovery,
            page_candidates,
            tree,
            seen,
            forced,
            current_active,
            ..
        } = scratch;
        let registration_removed = self.removed_registrations.read().count() > 0;
        let registrations_changed = !*initialized
            || self
                .registrations
                .iter()
                .any(|registration| registration.is_changed())
            || registration_removed;
        if registrations_changed {
            discovery.refresh_registrations(self.registrations.iter().map(|value| *value));
        }
        let presentation_changed = self.presentations.iter().next().is_some();
        let host_tree_removed =
            self.removed_host_windows.read().count() > 0 || self.removed_parents.read().count() > 0;
        let full_scan =
            !*initialized || registrations_changed || presentation_changed || host_tree_removed;
        *initialized = true;
        discovery.wanted.clear();
        discovery.released.clear();
        page_candidates.clear();
        tree.clear();
        seen.clear();
        forced.clear();
        current_active.clear();
        tree.extend(self.host_tree.iter());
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
        if full_scan {
            let candidates = state.p2();
            page_candidates.extend(candidates.iter().map(|candidate| candidate.id()));
            if presentation_changed || host_tree_removed {
                forced.extend(page_candidates.iter().copied());
            }
        } else {
            page_candidates.extend(discovery.retry.drain());
            page_candidates.extend(state.p3().iter());
            page_candidates.extend(self.dirty.iter());
        }
        page_candidates.extend(self.removed_hosted.read());
        page_candidates.extend(self.removed_layout.read());
        for entity in self.dirty.iter() {
            if let Ok(mut entity) = commands.get_entity(entity) {
                entity.try_remove::<Dirty<PageRegistration>>();
            }
        }
        full_scan
    }
}
