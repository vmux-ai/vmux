use std::marker::PhantomData;

use bevy_ecs::prelude::*;
use bevy_reflect::{Reflect, std_traits::ReflectDefault};

#[derive(Component, Clone, Copy, Debug, Reflect, Default, PartialEq, Eq)]
#[component(storage = "SparseSet")]
#[reflect(Component, Default)]
#[type_path = "vmux_ecs"]
pub struct Disabled;

#[derive(EntityEvent, Debug)]
pub struct Toggle<T: Component + Default> {
    #[event_target]
    pub entity: Entity,
    marker: PhantomData<fn() -> T>,
}

impl<T: Component + Default> From<Entity> for Toggle<T> {
    fn from(entity: Entity) -> Self {
        Self {
            entity,
            marker: PhantomData,
        }
    }
}

impl<T: Component + Default> Clone for Toggle<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: Component + Default> Copy for Toggle<T> {}

impl<T: Component + Default> PartialEq for Toggle<T> {
    fn eq(&self, other: &Self) -> bool {
        self.entity == other.entity
    }
}

impl<T: Component + Default> Eq for Toggle<T> {}

#[derive(EntityEvent, Debug)]
pub struct Toggled<T: Component> {
    #[event_target]
    pub entity: Entity,
    pub enabled: bool,
    pub(super) marker: PhantomData<fn() -> T>,
}

impl<T: Component> Clone for Toggled<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: Component> Copy for Toggled<T> {}

impl<T: Component> PartialEq for Toggled<T> {
    fn eq(&self, other: &Self) -> bool {
        self.entity == other.entity && self.enabled == other.enabled
    }
}

impl<T: Component> Eq for Toggled<T> {}
