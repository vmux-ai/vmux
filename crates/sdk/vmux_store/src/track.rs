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
        let domain_id = TypeId::of::<D>();
        let is_new_domain = {
            let world = app.world_mut();
            let registry = world
                .query_filtered::<Entity, With<TrackedComponents>>()
                .iter(world)
                .next()
                .unwrap_or_else(|| {
                    world
                        .spawn((
                            Name::new("Store tracking registry"),
                            TrackedComponents::default(),
                            TrackedDomains::default(),
                        ))
                        .id()
                });
            let Some(mut tracked) = world.get_mut::<TrackedComponents>(registry) else {
                return;
            };
            if !tracked.0.insert(key) {
                return;
            }
            let Some(mut domains) = world.get_mut::<TrackedDomains>(registry) else {
                return;
            };
            let added = domains.0.insert(domain_id);
            if added {
                world.spawn((
                    Name::new(format!("Track state {}", std::any::type_name::<D>())),
                    TrackState::<D>::default(),
                ));
                world.register_event_key::<Dirty<D>>();
            }
            added
        };
        if is_new_domain {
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

#[derive(Component)]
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

#[derive(Component, Default)]
struct TrackedComponents(HashSet<(TypeId, TypeId, TypeId)>);

#[derive(Component, Default)]
struct TrackedDomains(HashSet<TypeId>);

type PersistedChanged<T> = Or<(Added<T>, Changed<T>)>;

type TrackedScope<F> = Or<(F, With<IsResource>)>;

fn detect_change<D: Send + Sync + 'static, F: QueryFilter + 'static, T: Component>(
    _changed: Populated<(), (TrackedScope<F>, PersistedChanged<T>)>,
    mut states: Query<&mut TrackState<D>>,
) {
    if let Ok(mut state) = states.single_mut() {
        state.dirty = true;
    }
}

fn detect_removal<D: Send + Sync + 'static, F: QueryFilter + 'static, T: Component>(
    trigger: On<Remove<T>>,
    scope: Query<(), TrackedScope<F>>,
    mut states: Query<&mut TrackState<D>>,
) {
    if scope.contains(trigger.entity)
        && let Ok(mut state) = states.single_mut()
    {
        state.dirty = true;
    }
}

fn emit_dirty<D: Send + Sync + 'static>(
    mut states: Query<&mut TrackState<D>>,
    mut commands: Commands,
) {
    let Ok(mut state) = states.single_mut() else {
        return;
    };
    if !state.dirty {
        return;
    }
    state.dirty = false;
    commands.trigger(Dirty::<D>::default());
}
