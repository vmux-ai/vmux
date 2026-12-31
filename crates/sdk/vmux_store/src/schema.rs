use std::marker::PhantomData;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_ecs::reflect::AppTypeRegistry;
use bevy_reflect::{CreateTypeData, TypeRegistry};
use bevy_world_serialization::WorldFilter;

#[vmux_macro::phantom_default]
pub struct SchemaPlugin<S: Schema>(PhantomData<fn() -> S>);

impl<S: Schema> Plugin for SchemaPlugin<S> {
    fn build(&self, app: &mut App) {
        app.init_resource::<AppTypeRegistry>();
        let filter = {
            let mut registry = app.world().resource::<AppTypeRegistry>().write();
            S::register(&mut registry);
            S::filter(&registry)
        };
        S::track(app);
        let types = Types::<S> {
            filter,
            schema: PhantomData,
        };
        let world = app.world_mut();
        if let Some(entity) = world
            .query_filtered::<Entity, With<Types<S>>>()
            .iter(world)
            .next()
        {
            world.entity_mut(entity).insert(types);
        } else {
            world.spawn((
                Name::new(format!("Schema types {}", std::any::type_name::<S>())),
                types,
            ));
        }
    }
}

pub trait Schema: Send + Sync + Sized + 'static {
    fn register(registry: &mut TypeRegistry);

    fn filter(registry: &TypeRegistry) -> WorldFilter {
        <StoreDomain<Self> as Schema>::filter(registry)
    }

    fn track(_app: &mut App) {}
}

#[derive(Component)]
pub struct Types<S: Schema> {
    pub filter: WorldFilter,
    schema: PhantomData<fn() -> S>,
}

impl<S: Schema> Clone for Types<S> {
    fn clone(&self) -> Self {
        Self {
            filter: self.filter.clone(),
            schema: PhantomData,
        }
    }
}

pub struct StoreDomain<D>(PhantomData<fn() -> D>);

impl<D> Clone for StoreDomain<D> {
    fn clone(&self) -> Self {
        Self(PhantomData)
    }
}

impl<D> Default for StoreDomain<D> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<T, D: 'static> CreateTypeData<T> for StoreDomain<D> {
    fn create_type_data(_: ()) -> Self {
        Self(PhantomData)
    }
}

impl<D: 'static> Schema for StoreDomain<D> {
    fn register(_registry: &mut TypeRegistry) {}

    fn filter(registry: &TypeRegistry) -> WorldFilter {
        let mut filter = WorldFilter::deny_all();
        for registration in registry.iter() {
            if registration.data::<Self>().is_some() {
                filter = filter.allow_by_id(registration.type_id());
            }
        }
        filter
    }
}
