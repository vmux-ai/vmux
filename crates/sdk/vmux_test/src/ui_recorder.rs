use std::collections::HashMap;
use std::marker::PhantomData;

use bevy_app::{App, Last, Plugin, PostUpdate};
use bevy_ecs::prelude::{
    Changed, Component, Entity, IntoScheduleConfigs, Name, On, Query, Resource, Single, With,
};
use vmux_api::UiState as UiStateContract;
use vmux_ecs::{UiState, UiStateEmitSet, UiStateFlushSet, UiStateWrite};

#[vmux_ecs::phantom_default]
pub struct UiStateRecorderPlugin<S: UiStateContract>(PhantomData<fn() -> S>);

#[derive(Resource)]
struct UiStateRecorderRegistered<S: UiStateContract>(PhantomData<fn() -> S>);

impl<S: UiStateContract> Plugin for UiStateRecorderPlugin<S> {
    fn build(&self, app: &mut App) {
        if app
            .world()
            .contains_resource::<UiStateRecorderRegistered<S>>()
        {
            return;
        }
        app.insert_resource(UiStateRecorderRegistered::<S>(PhantomData))
            .add_observer(record::<S>)
            .add_systems(
                PostUpdate,
                capture_state_updates::<S>.before(UiStateFlushSet),
            )
            .add_systems(Last, capture_state_updates::<S>.before(UiStateEmitSet));
        if app
            .world_mut()
            .query_filtered::<Entity, With<RecordedUiState<S>>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut().spawn((
                Name::new("Recorded UI state"),
                RecordedUiState::<S>::default(),
            ));
        }
    }

    fn is_unique(&self) -> bool {
        false
    }
}

#[derive(Component)]
pub struct RecordedUiState<S: UiStateContract> {
    pub writes: Vec<(Entity, S::Update)>,
    recorded_from_write: HashMap<Entity, usize>,
}

impl<S: UiStateContract> Default for RecordedUiState<S> {
    fn default() -> Self {
        Self {
            writes: Vec::new(),
            recorded_from_write: HashMap::new(),
        }
    }
}

fn record<S: UiStateContract>(
    trigger: On<UiStateWrite<S>>,
    mut recorded: Single<&mut RecordedUiState<S>>,
) {
    let event = trigger.event();
    let page = event.webview;
    recorded.writes.push((page, event.update.clone()));
    *recorded.recorded_from_write.entry(page).or_default() += 1;
}

fn capture_state_updates<S: UiStateContract>(
    states: Query<(Entity, &UiState<S>), Changed<UiState<S>>>,
    mut recorded: Single<&mut RecordedUiState<S>>,
) {
    for (page, state) in &states {
        let pending = state.updates.as_slice();
        if pending.is_empty() {
            continue;
        }
        let skip = recorded
            .recorded_from_write
            .remove(&page)
            .unwrap_or(0)
            .min(pending.len());
        for update in &pending[skip..] {
            recorded.writes.push((page, update.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[vmux_api::ui_state(Default, Eq)]
    struct CounterUiState {
        count: i32,
    }

    #[test]
    fn recorder_captures_ui_state_writes_per_page() {
        let mut app = App::new();
        app.add_plugins(UiStateRecorderPlugin::<CounterUiState>::default());
        let first = app.world_mut().spawn_empty().id();
        let second = app.world_mut().spawn_empty().id();

        app.world_mut()
            .trigger(UiStateWrite::<CounterUiState>::from_event(
                first,
                &CounterUiState { count: 1 },
            ));
        app.world_mut()
            .trigger(UiStateWrite::<CounterUiState>::from_event(
                second,
                &CounterUiState { count: 2 },
            ));
        app.world_mut()
            .trigger(UiStateWrite::<CounterUiState>::from_event(
                first,
                &CounterUiState { count: 3 },
            ));

        let world = app.world_mut();
        let recorded = world
            .query::<&RecordedUiState<CounterUiState>>()
            .single(world)
            .unwrap();
        assert_eq!(recorded.writes.len(), 3);
        assert_eq!(
            recorded.writes.last().map(|(_, update)| update),
            Some(&CounterUiState { count: 3 })
        );
        assert_eq!(
            recorded
                .writes
                .iter()
                .rev()
                .find(|(target, _)| *target == second)
                .map(|(_, update)| update),
            Some(&CounterUiState { count: 2 })
        );
        assert_eq!(
            recorded
                .writes
                .iter()
                .filter(|(target, _)| *target == first)
                .count(),
            2
        );
    }
}
