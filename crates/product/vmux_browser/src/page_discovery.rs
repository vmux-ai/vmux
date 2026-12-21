use bevy::ecs::archetype::ArchetypeId;
use bevy::ecs::relationship::Relationship;
use bevy::ecs::world::EntityRef;
use bevy::prelude::*;
use bevy_cef::prelude::HostWindow;
use vmux_ecs::PageMetadata;
use vmux_ecs::page::HostsPage;
use vmux_layout::LayoutCef;
use vmux_layout::presentation::Layer as PresentationLayer;
use vmux_page::{PageClaimDirty, PagePlacement, PageRegistration, PageRegistrationOps};

use crate::native_focus::HostedSurface;
use crate::present::WindowFrameQueries;

pub(crate) struct PageDiscoveryPlugin;

impl Plugin for PageDiscoveryPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<OpenScratch>()
            .add_systems(Update, discover_claims.in_set(PageDiscoverySet))
            .add_observer(mark_candidate_added::<HostsPage>)
            .add_observer(mark_candidate_removed::<HostsPage>)
            .add_observer(mark_candidate_added::<LayoutCef>)
            .add_observer(mark_candidate_removed::<LayoutCef>);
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
        let page = registration.page;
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
                if !PageRegistrationOps(registration).answers_for(entity, &metadata.url) {
                    return None;
                }
            }
        }
        let Some(url) = entity
            .get::<PageMetadata>()
            .map(|metadata| metadata.url.as_str())
        else {
            return Some((3, page.url.len()));
        };
        if url == page.url {
            return Some((2, page.url.len()));
        }
        if page.answers_for(url) {
            return Some((1, page.url.len()));
        }
        Some((3, page.url.len()))
    }
}

#[derive(Default)]
pub(crate) struct PageDiscovery {
    registrations: Vec<PageRegistration>,
    claims: bevy::ecs::entity::EntityHashMap<PageClaim>,
    candidates: bevy::ecs::entity::EntityHashSet,
    pub(crate) wanted: Vec<(Entity, PageRegistration, (u8, usize), bool)>,
    pub(crate) released: Vec<Entity>,
    retry: bevy::ecs::entity::EntityHashSet,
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

    pub(crate) fn retry_wanted(&mut self) {
        for (entity, _, _, _) in &self.wanted {
            self.claims.remove(entity);
            self.retry.insert(*entity);
        }
    }
}

#[derive(Resource, Default)]
pub(crate) struct OpenScratch {
    initialized: bool,
    reported_waiting: bool,
    pub(crate) generations: u64,
    pub(crate) discovery: PageDiscovery,
    page_candidates: Vec<Entity>,
    tree: Vec<Entity>,
    seen: bevy::ecs::entity::EntityHashSet,
    forced: bevy::ecs::entity::EntityHashSet,
    current_active: bevy::ecs::entity::EntityHashSet,
    pub(crate) active_waiting: bevy::ecs::entity::EntityHashSet,
}

pub(crate) trait WaitingReport {
    fn report_waiting(&mut self, reason: &str);
}

impl WaitingReport for OpenScratch {
    fn report_waiting(&mut self, reason: &str) {
        if !self.reported_waiting {
            self.reported_waiting = true;
            info!("browser_platform: waiting, {reason}");
        }
    }
}

#[derive(bevy::ecs::system::SystemParam)]
pub(crate) struct PageClaims<'w, 's> {
    entities: Query<'w, 's, EntityRef<'static>, Without<bevy::ecs::resource::IsResource>>,
}

impl<'w, 's> std::ops::Deref for PageClaims<'w, 's> {
    type Target = Query<'w, 's, EntityRef<'static>, Without<bevy::ecs::resource::IsResource>>;
    fn deref(&self) -> &Self::Target {
        &self.entities
    }
}

impl PageClaims<'_, '_> {
    fn claim(
        &self,
        discovery: &mut PageDiscovery,
        candidate: EntityRef<'_>,
        force: bool,
    ) -> Option<(PageRegistration, (u8, usize), bool)> {
        let entity = candidate.id();
        let archetype = candidate.archetype().id();
        let metadata_changed = candidate
            .get_ref::<PageMetadata>()
            .is_some_and(|metadata| metadata.is_changed());
        let handoff_changed = candidate
            .get_ref::<vmux_layout::hosted_page::SurfaceHandoff>()
            .is_some_and(|handoff| handoff.is_changed());
        if !force
            && !metadata_changed
            && !handoff_changed
            && let Some(claim) = discovery.claims.get(&entity)
            && claim.archetype == archetype
            && !PageRegistrationOps(claim.registration).instance_changed(candidate)
        {
            return None;
        }
        let host_window = self.host_window(entity);
        let previous = discovery.claims.get(&entity).copied();
        let mut selected = None;
        for registration in &discovery.registrations {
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
                let instance_present =
                    PageRegistrationOps(registration).instance_present(candidate);
                let changed = previous.is_none_or(|claim| {
                    !PageRegistrationOps(claim.registration).same_as(registration)
                        || claim.instance_present != instance_present
                        || claim.host_window != host_window
                });
                discovery.claims.insert(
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
                discovery.claims.remove(&entity);
            }
        }
        None
    }

    pub(crate) fn host_window(&self, entity: Entity) -> Option<Entity> {
        let mut current = entity;
        loop {
            let entity = self.entities.get(current).ok()?;
            if let Some(host) = entity.get::<HostWindow>() {
                return Some(host.0);
            }
            current = entity.get::<ChildOf>().map(Relationship::get)?;
        }
    }
}

#[derive(bevy::ecs::system::SystemParam)]
struct OpenChanges<'w, 's> {
    registrations: Query<'w, 's, Ref<'static, PageRegistration>>,
    host_tree: Query<'w, 's, Entity, Or<(Changed<HostWindow>, Changed<ChildOf>)>>,
    presentations: Query<'w, 's, (), Changed<PresentationLayer>>,
    dirty: Query<'w, 's, Entity, With<PageClaimDirty>>,
    removed_registrations: RemovedComponents<'w, 's, PageRegistration>,
    removed_host_windows: RemovedComponents<'w, 's, HostWindow>,
    removed_parents: RemovedComponents<'w, 's, ChildOf>,
    removed_hosted: RemovedComponents<'w, 's, HostsPage>,
    removed_layout: RemovedComponents<'w, 's, LayoutCef>,
}

fn mark_candidate_added<C: Component>(event: On<Add<C>>, mut commands: Commands) {
    commands.entity(event.entity).try_insert(PageClaimDirty);
}

fn mark_candidate_removed<C: Component>(event: On<Remove<C>>, mut commands: Commands) {
    commands.entity(event.entity).try_insert(PageClaimDirty);
}

fn discover_claims(
    mut state: ParamSet<(
        PageClaims,
        Query<&mut vmux_layout::hosted_page::SurfaceHandoff>,
        Query<
            EntityRef,
            (
                Or<(With<HostsPage>, With<LayoutCef>)>,
                Without<bevy::ecs::resource::IsResource>,
            ),
        >,
        Query<
            Entity,
            Or<(
                Changed<PageMetadata>,
                Changed<vmux_layout::hosted_page::SurfaceHandoff>,
            )>,
        >,
    )>,
    mut changes: OpenChanges,
    frame_queries: WindowFrameQueries,
    time: Res<Time>,
    mut scratch: ResMut<OpenScratch>,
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
    } = &mut *scratch;
    {
        let entities = state.p0();
        for &entity in page_candidates.iter() {
            if seen.contains(&entity) {
                continue;
            }
            let Ok(candidate) = entities.get(entity) else {
                discovery.claims.remove(&entity);
                discovery.candidates.remove(&entity);
                active_waiting.remove(&entity);
                continue;
            };
            if !candidate.contains::<HostsPage>() && !candidate.contains::<LayoutCef>() {
                discovery.claims.remove(&entity);
                discovery.candidates.remove(&entity);
                active_waiting.remove(&entity);
                continue;
            }
            seen.insert(entity);
            discovery.candidates.insert(entity);
            if matches!(
                frame_queries.presentation(entity),
                PresentationLayer::Current | PresentationLayer::Incoming
            ) {
                current_active.insert(entity);
            }
            if let Some((registration, priority, changed)) =
                entities.claim(discovery, candidate, forced.contains(&entity))
            {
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
    let now = time.elapsed();
    {
        let mut handoffs = state.p1();
        for (entity, _, _, _) in &discovery.wanted {
            let active = current_active.contains(entity);
            let newly_active = active && !active_waiting.contains(entity);
            let Ok(mut handoff) = handoffs.get_mut(*entity) else {
                continue;
            };
            let ops = vmux_layout::hosted_page::SurfaceHandoffOps(&handoff);
            if !ops.navigation_started() && (newly_active || !active && ops.timed_out(now)) {
                vmux_layout::hosted_page::SurfaceHandoffMut(&mut handoff).defer(now);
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
    #[allow(clippy::type_complexity)]
    fn collect_candidates(
        &mut self,
        state: &mut ParamSet<(
            PageClaims,
            Query<&mut vmux_layout::hosted_page::SurfaceHandoff>,
            Query<
                EntityRef,
                (
                    Or<(With<HostsPage>, With<LayoutCef>)>,
                    Without<bevy::ecs::resource::IsResource>,
                ),
            >,
            Query<
                Entity,
                Or<(
                    Changed<PageMetadata>,
                    Changed<vmux_layout::hosted_page::SurfaceHandoff>,
                )>,
            >,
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
                entity.try_remove::<PageClaimDirty>();
            }
        }
        full_scan
    }
}
