use std::marker::PhantomData;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::{Entity, On, ResMut, Resource};
use vmux_api::UiState as UiStateContract;
use vmux_ecs::UiStateWrite;

#[vmux_ecs::phantom_default]
pub struct UiStateRecorderPlugin<S: UiStateContract>(PhantomData<fn() -> S>);

impl<S: UiStateContract> Plugin for UiStateRecorderPlugin<S> {
    fn build(&self, app: &mut App) {
        app.init_resource::<RecordedUiState<S>>()
            .add_observer(record::<S>);
    }

    fn is_unique(&self) -> bool {
        false
    }
}

#[derive(Resource)]
pub struct RecordedUiState<S: UiStateContract> {
    pub writes: Vec<(Entity, S::Update)>,
}

impl<S: UiStateContract> Default for RecordedUiState<S> {
    fn default() -> Self {
        Self { writes: Vec::new() }
    }
}

fn record<S: UiStateContract>(
    trigger: On<UiStateWrite<S>>,
    mut recorded: ResMut<RecordedUiState<S>>,
) {
    let event = trigger.event();
    recorded
        .writes
        .push((event.webview(), event.update().clone()));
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

        let recorded = app.world().resource::<RecordedUiState<CounterUiState>>();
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
