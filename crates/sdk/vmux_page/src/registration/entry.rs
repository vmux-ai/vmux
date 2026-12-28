use std::collections::HashMap;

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
    pub claim: Option<ComponentId>,
    pub instance_component: Option<ComponentId>,
    pub instance_reactive: bool,
}
