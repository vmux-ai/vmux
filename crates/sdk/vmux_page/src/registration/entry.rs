use std::collections::HashMap;

use bevy_ecs::change_detection::Tick;
use bevy_ecs::component::ComponentId;
use bevy_ecs::prelude::{Component, Entity};
use bevy_ecs::world::EntityRef;

use crate::{Instance, Page};

pub(super) type ReadInstance = for<'w> fn(EntityRef<'w>) -> Instance;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PagePlacement {
    Layout,
    Pane,
    Modal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PageRegistrationId(pub usize);

#[derive(Default)]
pub struct PageCatalog {
    registrations: Vec<(&'static Page, Option<ReadInstance>)>,
    hosted: HashMap<Entity, &'static Page>,
    startup: Option<&'static Page>,
}

impl PageCatalog {
    pub(super) fn register(
        &mut self,
        page: &'static Page,
        instance: Option<ReadInstance>,
    ) -> PageRegistrationId {
        let id = PageRegistrationId(self.registrations.len());
        self.registrations.push((page, instance));
        id
    }

    pub fn page(&self, id: PageRegistrationId) -> &'static Page {
        self.registrations[id.0].0
    }

    pub fn instance(&self, id: PageRegistrationId, entity: EntityRef<'_>) -> Instance {
        match self.registrations[id.0].1 {
            Some(read) => read(entity),
            None => Instance::default(),
        }
    }

    pub fn register_hosted(&mut self, entity: Entity, page: &'static Page) {
        self.hosted.insert(entity, page);
    }

    pub fn hosted(&self, entity: Entity) -> Option<&'static Page> {
        self.hosted.get(&entity).copied()
    }

    pub fn remove_hosted(&mut self, entity: Entity) {
        self.hosted.remove(&entity);
    }

    pub fn set_startup(&mut self, page: Option<&'static Page>) {
        self.startup = page;
    }

    pub fn startup(&self) -> Option<&'static Page> {
        self.startup
    }
}

#[derive(Component, Clone, Copy)]
pub struct PageRegistration {
    pub id: PageRegistrationId,
    pub url: &'static str,
    pub document_url: &'static str,
    pub title: &'static str,
    pub reports_title: bool,
    pub owns_subtree: bool,
    pub transparent: bool,
    pub placement: PagePlacement,
    pub(super) claim: Option<ComponentId>,
    pub(super) instance_component: Option<ComponentId>,
    pub(super) instance_reactive: bool,
}

#[derive(Clone, Copy)]
pub struct PageRegistrationOps(pub PageRegistration);

impl PageRegistrationOps {
    pub fn same_as(self, other: PageRegistration) -> bool {
        self.0.id == other.id && self.0.placement == other.placement
    }

    pub fn archetype_sensitive(self) -> bool {
        self.0.instance_component.is_some() || self.0.claim.is_some()
    }

    pub fn matches_url(self, url: &str) -> bool {
        vmux_api::RoutePattern::new(self.0.url, self.0.owns_subtree).matches(url)
            || vmux_api::RoutePattern::new(self.0.document_url, self.0.owns_subtree).matches(url)
    }

    pub fn answers_for(self, entity: EntityRef<'_>, url: &str) -> bool {
        match self.0.claim {
            Some(claim) => entity.contains_id(claim),
            None => self.matches_url(url),
        }
    }

    pub fn instance_changed(self, entity: EntityRef<'_>, last_run: Tick, this_run: Tick) -> bool {
        self.0.instance_reactive
            && self
                .0
                .instance_component
                .and_then(|component| entity.get_change_ticks_by_id(component))
                .is_some_and(|ticks| ticks.is_changed(last_run, this_run))
    }

    pub fn instance_present(self, entity: EntityRef<'_>) -> bool {
        self.0
            .instance_component
            .is_some_and(|component| entity.contains_id(component))
    }
}
