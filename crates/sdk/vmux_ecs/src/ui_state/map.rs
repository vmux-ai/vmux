use std::marker::PhantomData;

use bevy_app::{App, Last, Plugin};
use bevy_ecs::prelude::{
    Add, Changed, Commands, Component, Entity, EntityEvent, IntoScheduleConfigs, On, Populated,
    Query, Resource, With,
};

use super::{UiState, UiStateEmitSet, UiStatePlugin, UiStateWrite};
use crate::channel::wire::{UiState as UiStateContract, UiStateSet};
use crate::ui::UiPageReady;

#[crate::phantom_default]
pub struct UiStateMapPlugin<C, S>(PhantomData<fn() -> (C, S)>);

#[derive(Resource)]
struct RegisteredUiStateMap<C, S>(PhantomData<fn() -> (C, S)>);

impl<C, S> Plugin for UiStateMapPlugin<C, S>
where
    C: Component,
    S: UiStateContract + UiStateSet + PartialEq + Into<S::Update> + for<'a> From<&'a C>,
{
    fn build(&self, app: &mut App) {
        app.add_plugins(UiStatePlugin::<S>::default());
        if !app
            .world()
            .contains_resource::<RegisteredUiStateMap<C, S>>()
        {
            app.insert_resource(RegisteredUiStateMap::<C, S>(PhantomData))
                .add_observer(attach_state::<C, S>)
                .add_observer(replay_ready::<C, S>)
                .add_systems(
                    Last,
                    write_changed::<C, S>
                        .in_set(crate::FrameSet::Project)
                        .before(UiStateEmitSet),
                );
        }
    }

    fn is_unique(&self) -> bool {
        false
    }
}

fn attach_state<C, S>(
    trigger: On<Add<C>>,
    existing: Query<(), With<UiState<S>>>,
    mut commands: Commands,
) where
    C: Component,
    S: UiStateContract,
{
    let entity = trigger.event_target();
    if !existing.contains(entity) {
        commands.entity(entity).try_insert(UiState::<S>::default());
    }
}

fn replay_ready<C, S>(trigger: On<UiPageReady>, sources: Query<&C>, mut commands: Commands)
where
    C: Component,
    S: UiStateContract + Into<S::Update> + for<'a> From<&'a C>,
{
    let page = trigger.event().page;
    if let Ok(source) = sources.get(page) {
        let state = S::from(source);
        commands.trigger(UiStateWrite::<S>::from_event(page, &state));
    }
}

fn write_changed<C, S>(changed: Populated<(Entity, &C), Changed<C>>, mut commands: Commands)
where
    C: Component,
    S: UiStateContract + Into<S::Update> + for<'a> From<&'a C>,
{
    for (entity, source) in &changed {
        let state = S::from(source);
        commands.trigger(UiStateWrite::<S>::from_event(entity, &state));
    }
}
