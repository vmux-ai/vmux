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

pub struct RecordedUiStateView<'a, S: UiStateContract>(pub &'a RecordedUiState<S>);

impl<'a, S: UiStateContract> RecordedUiStateView<'a, S> {
    pub fn writes(self) -> &'a [(Entity, S::Update)] {
        &self.0.writes
    }

    pub fn for_page(self, page: Entity) -> Vec<&'a S::Update> {
        self.0
            .writes
            .iter()
            .filter(|(target, _)| *target == page)
            .map(|(_, update)| update)
            .collect()
    }

    pub fn last(self) -> Option<&'a S::Update> {
        self.0.writes.last().map(|(_, update)| update)
    }

    pub fn last_for_page(self, page: Entity) -> Option<&'a S::Update> {
        self.0
            .writes
            .iter()
            .rev()
            .find(|(target, _)| *target == page)
            .map(|(_, update)| update)
    }

    pub fn len(self) -> usize {
        self.0.writes.len()
    }

    pub fn is_empty(self) -> bool {
        self.0.writes.is_empty()
    }
}

fn record<S: UiStateContract>(
    trigger: On<UiStateWrite<S>>,
    mut recorded: ResMut<RecordedUiState<S>>,
) {
    let event = trigger.event();
    recorded.writes.push((
        vmux_ecs::UiStateWriteOps(&event).webview(),
        vmux_ecs::UiStateWriteOps(&event).update().clone(),
    ));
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

        let recorded =
            RecordedUiStateView(app.world().resource::<RecordedUiState<CounterUiState>>());
        assert_eq!(recorded.0.writes.len(), 3);
        assert_eq!(
            RecordedUiStateView(recorded.0).last(),
            Some(&CounterUiState { count: 3 })
        );
        assert_eq!(
            RecordedUiStateView(recorded.0).last_for_page(second),
            Some(&CounterUiState { count: 2 })
        );
        assert_eq!(RecordedUiStateView(recorded.0).for_page(first).len(), 2);
    }
}
