use bevy_ecs::prelude::Component;
use bevy_ecs::world::EntityRef;

use crate::{Instance, Page};

pub(super) type ReadInstance = for<'w> fn(EntityRef<'w>) -> Instance;
pub(super) type ClaimsPage = for<'w> fn(EntityRef<'w>) -> bool;
pub(super) type InstanceChanged = for<'w> fn(EntityRef<'w>) -> bool;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PagePlacement {
    Layout,
    Pane,
    Modal,
}

#[derive(Component, Clone, Copy)]
pub struct PageRegistration {
    pub page: &'static Page,
    pub placement: PagePlacement,
    #[allow(unknown_lints, vmux_ecs_ownership)]
    pub(super) instance: Option<ReadInstance>,
    #[allow(unknown_lints, vmux_ecs_ownership)]
    pub(super) instance_changed: Option<InstanceChanged>,
    #[allow(unknown_lints, vmux_ecs_ownership)]
    pub(super) instance_present: Option<ClaimsPage>,
    #[allow(unknown_lints, vmux_ecs_ownership)]
    pub(super) claim: Option<ClaimsPage>,
}

#[derive(Clone, Copy)]
pub struct PageRegistrationOps(pub PageRegistration);

impl PageRegistrationOps {
    pub fn same_as(self, other: PageRegistration) -> bool {
        std::ptr::eq(self.0.page, other.page) && self.0.placement == other.placement
    }

    pub fn archetype_sensitive(self) -> bool {
        self.0.instance.is_some() || self.0.claim.is_some()
    }

    pub fn answers_for(self, entity: EntityRef<'_>, url: &str) -> bool {
        match self.0.claim {
            Some(claim) => claim(entity),
            None => self.0.page.answers_for(url),
        }
    }

    pub fn instance(self, entity: EntityRef<'_>) -> Instance {
        match self.0.instance {
            Some(read) => read(entity),
            None => Instance::default(),
        }
    }

    pub fn instance_changed(self, entity: EntityRef<'_>) -> bool {
        self.0
            .instance_changed
            .is_some_and(|changed| changed(entity))
    }

    pub fn instance_present(self, entity: EntityRef<'_>) -> bool {
        self.0
            .instance_present
            .is_some_and(|present| present(entity))
    }
}
