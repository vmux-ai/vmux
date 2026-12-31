use std::marker::PhantomData;

use bevy_app::{App, First, Plugin};
use bevy_ecs::prelude::*;
use vmux_ecs::Dirty;

use super::PageRegistration;

pub(super) struct PageDependencyPlugin<C>(pub(super) PhantomData<fn() -> C>);

#[derive(Resource)]
pub(super) struct ReactivePageDependency<C>(pub(super) PhantomData<fn() -> C>);

impl<C: Component> Plugin for PageDependencyPlugin<C> {
    fn build(&self, app: &mut App) {
        app.add_observer(mark_added::<C>)
            .add_observer(mark_removed::<C>)
            .add_systems(
                First,
                mark_changed::<C>.run_if(resource_exists::<ReactivePageDependency<C>>),
            );
    }
}

fn mark_added<C: Component>(event: On<Add<C>>, mut commands: Commands) {
    commands
        .entity(event.entity)
        .try_insert(Dirty::<PageRegistration>::default());
}

fn mark_removed<C: Component>(event: On<Remove<C>>, mut commands: Commands) {
    commands
        .entity(event.entity)
        .try_insert(Dirty::<PageRegistration>::default());
}

fn mark_changed<C: Component>(
    _reactive: Res<ReactivePageDependency<C>>,
    changed: Populated<Entity, Changed<C>>,
    mut commands: Commands,
) {
    for entity in &changed {
        commands
            .entity(entity)
            .try_insert(Dirty::<PageRegistration>::default());
    }
}
