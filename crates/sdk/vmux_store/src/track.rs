use std::any::TypeId;
use std::collections::HashSet;
use std::marker::PhantomData;

use bevy_app::{App, Plugin, PostUpdate};
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryFilter;
use bevy_ecs::resource::IsResource;

use crate::autosave::{AutoSaveSet, Dirty};

#[vmux_macro::phantom_default]
pub struct TrackDomainPlugin<D, F, T>(PhantomData<fn() -> (D, F, T)>);

impl<D, F, T> Plugin for TrackDomainPlugin<D, F, T>
where
    D: Send + Sync + 'static,
    F: QueryFilter + 'static,
    T: Component,
{
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        let key = (TypeId::of::<D>(), TypeId::of::<F>(), TypeId::of::<T>());
        if !app
            .world_mut()
            .get_resource_or_init::<TrackedComponents>()
            .0
            .insert(key)
        {
            return;
        }
        let domain_id = TypeId::of::<D>();
        if app
            .world_mut()
            .get_resource_or_init::<TrackedDomains>()
            .0
            .insert(domain_id)
        {
            app.init_resource::<TrackState<D>>();
            app.world_mut().register_event_key::<Dirty<D>>();
            app.configure_sets(
                PostUpdate,
                (TrackSet::Detect, TrackSet::Emit)
                    .chain()
                    .in_set(AutoSaveSet::Track),
            )
            .add_systems(PostUpdate, emit_dirty::<D>.in_set(TrackSet::Emit));
        }
        app.add_systems(
            PostUpdate,
            detect_change::<D, F, T>.in_set(TrackSet::Detect),
        )
        .add_observer(detect_removal::<D, F, T>);
    }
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

type PersistedChanged<T> = Or<(Added<T>, Changed<T>)>;

type TrackedScope<F> = Or<(F, With<IsResource>)>;

fn detect_change<D: Send + Sync + 'static, F: QueryFilter + 'static, T: Component>(
    _changed: Populated<(), (TrackedScope<F>, PersistedChanged<T>)>,
    mut state: ResMut<TrackState<D>>,
) {
    state.dirty = true;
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
