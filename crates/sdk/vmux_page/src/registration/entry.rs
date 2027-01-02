use std::collections::HashMap;

use bevy_ecs::component::ComponentId;
use bevy_ecs::prelude::{Component, Entity};
use bevy_ecs::world::EntityRef;

use crate::{Instance, Page};

pub(super) type ReadInstance = for<'w> fn(EntityRef<'w>) -> Instance;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    Layout,
    Pane,
    Modal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RegistrationId(pub usize);

#[derive(Default)]
pub struct Catalog {
    pub(super) registrations: Vec<(&'static Page, Option<ReadInstance>)>,
    pub hosted: HashMap<Entity, &'static Page>,
    pub startup: Option<&'static Page>,
}

pub struct CatalogPage(pub &'static Page);

impl From<(&Catalog, RegistrationId)> for CatalogPage {
    fn from((catalog, id): (&Catalog, RegistrationId)) -> Self {
        Self(catalog.registrations[id.0].0)
    }
}

impl From<(&Catalog, RegistrationId, EntityRef<'_>)> for Instance {
    fn from((catalog, id, entity): (&Catalog, RegistrationId, EntityRef<'_>)) -> Self {
        match catalog.registrations[id.0].1 {
            Some(read) => read(entity),
            None => Self::default(),
        }
    }
}

#[derive(Component, Clone, Copy)]
pub struct Registration {
    pub id: RegistrationId,
    pub url: &'static str,
    pub document_url: &'static str,
    pub title: &'static str,
    pub reports_title: bool,
    pub owns_subtree: bool,
    pub transparent: bool,
    pub placement: Placement,
    pub claim: Option<ComponentId>,
    pub instance_component: Option<ComponentId>,
    pub instance_reactive: bool,
}
