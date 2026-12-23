use std::any::TypeId;
use std::collections::HashSet;
use std::marker::PhantomData;

use bevy_app::{App, PostUpdate};
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryFilter;
use bevy_ecs::reflect::AppTypeRegistry;
use bevy_ecs::resource::IsResource;
use bevy_reflect::{GetTypeRegistration, Reflect, TypePath};
use moonshine_save::prelude::Save;

use crate::autosave::{AutoSaveSet, Dirty};
use crate::schema::StoreDomain;
use crate::validate::{ReflectStoreValidator, StoreValidator};

pub trait StoreAppExt {
    fn register_domain<D, T>(&mut self) -> &mut Self
    where
        D: Send + Sync + 'static,
        T: Component + Reflect + TypePath + GetTypeRegistration;

    fn track_domain<D, F, T>(&mut self) -> &mut Self
    where
        D: Send + Sync + 'static,
        F: QueryFilter + 'static,
        T: Component;

    fn register_store_validator<T>(
        &mut self,
        name: &'static str,
        rejects: fn(&str) -> bool,
    ) -> &mut Self
    where
        T: Reflect + TypePath + GetTypeRegistration + 'static;
}

#[vmux_macro::system_set]
enum TrackSet {
    Detect,
    Emit,
}

#[derive(Resource)]
struct TrackState<D: Send + Sync + 'static> {
    dirty: bool,
    marker: PhantomData<fn() -> D>,
}

impl<D: Send + Sync + 'static> Default for TrackState<D> {
    fn default() -> Self {
        Self {
            dirty: false,
            marker: PhantomData,
        }
    }
}

#[derive(Resource, Default)]
struct TrackedComponents(HashSet<(TypeId, TypeId, TypeId)>);

#[derive(Resource, Default)]
struct TrackedDomains(HashSet<TypeId>);

impl StoreAppExt for App {
    fn register_domain<D, T>(&mut self) -> &mut Self
    where
        D: Send + Sync + 'static,
        T: Component + Reflect + TypePath + GetTypeRegistration,
    {
        self.register_type::<T>()
            .register_type_data::<T, StoreDomain<D>>()
            .track_domain::<D, With<Save>, T>()
    }

    fn track_domain<D, F, T>(&mut self) -> &mut Self
    where
        D: Send + Sync + 'static,
        F: QueryFilter + 'static,
        T: Component,
    {
        let key = (TypeId::of::<D>(), TypeId::of::<F>(), TypeId::of::<T>());
        if !self
            .world_mut()
            .get_resource_or_init::<TrackedComponents>()
            .0
            .insert(key)
        {
            return self;
        }
        let domain_id = TypeId::of::<D>();
        if self
            .world_mut()
            .get_resource_or_init::<TrackedDomains>()
            .0
            .insert(domain_id)
        {
            self.init_resource::<TrackState<D>>();
            self.world_mut().register_event_key::<Dirty<D>>();
            self.configure_sets(
                PostUpdate,
                (TrackSet::Detect, TrackSet::Emit)
                    .chain()
                    .in_set(AutoSaveSet::Track),
            )
            .add_systems(PostUpdate, emit_dirty::<D>.in_set(TrackSet::Emit));
        }
        self.add_systems(
            PostUpdate,
            detect_change::<D, F, T>.in_set(TrackSet::Detect),
        )
        .add_observer(detect_removal::<D, F, T>)
    }

    fn register_store_validator<T>(
        &mut self,
        name: &'static str,
        rejects: fn(&str) -> bool,
    ) -> &mut Self
    where
        T: Reflect + TypePath + GetTypeRegistration + 'static,
    {
        self.register_type::<T>();
        let rule = TypeId::of::<T>();
        if let Some(registration) = self
            .world()
            .resource::<AppTypeRegistry>()
            .write()
            .get_mut(rule)
        {
            registration.insert(ReflectStoreValidator::new(rejects));
        }
        let already_registered = self
            .world_mut()
            .query::<&StoreValidator>()
            .iter(self.world())
            .any(|validator| validator.rule == rule);
        if !already_registered {
            self.world_mut()
                .spawn((Name::new(name), StoreValidator { name, rule }));
        }
        self
    }
}

type PersistedChanged<T> = Or<(Added<T>, Changed<T>)>;

type TrackedScope<F> = Or<(F, With<IsResource>)>;

fn detect_change<D: Send + Sync + 'static, F: QueryFilter + 'static, T: Component>(
    changed: Query<(), (TrackedScope<F>, PersistedChanged<T>)>,
    mut state: ResMut<TrackState<D>>,
) {
    if !changed.is_empty() {
        state.dirty = true;
    }
}

fn detect_removal<D: Send + Sync + 'static, F: QueryFilter + 'static, T: Component>(
    trigger: On<Remove<T>>,
    scope: Query<(), TrackedScope<F>>,
    mut state: ResMut<TrackState<D>>,
) {
    if scope.contains(trigger.entity) {
        state.dirty = true;
    }
}

fn emit_dirty<D: Send + Sync + 'static>(mut state: ResMut<TrackState<D>>, mut commands: Commands) {
    if !state.dirty {
        return;
    }
    state.dirty = false;
    commands.trigger(Dirty::<D>::default());
}
