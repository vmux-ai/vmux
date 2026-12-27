use std::marker::PhantomData;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::{Event, On, ResMut, Resource};

#[derive(Resource, Debug, PartialEq, Eq)]
pub struct EventRecorder<E: Event>(pub Vec<E>);

impl<E: Event> Default for EventRecorder<E> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

#[vmux_ecs::phantom_default]
pub struct EventRecorderPlugin<E: Event + Clone>(PhantomData<fn() -> E>);

#[derive(Resource)]
struct EventRecorderRegistered<E: Event>(PhantomData<fn() -> E>);

impl<E: Event + Clone> Plugin for EventRecorderPlugin<E> {
    fn build(&self, app: &mut App) {
        if app
            .world()
            .contains_resource::<EventRecorderRegistered<E>>()
        {
            return;
        }
        app.insert_resource(EventRecorderRegistered::<E>(PhantomData))
            .init_resource::<EventRecorder<E>>()
            .add_observer(record_event::<E>);
    }

    fn is_unique(&self) -> bool {
        false
    }
}

fn record_event<E: Event + Clone>(trigger: On<E>, mut recorder: ResMut<EventRecorder<E>>) {
    recorder.0.push(trigger.event().clone());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TestApp;

    #[derive(Event, Clone, Debug, PartialEq, Eq)]
    struct SampleEvent(u32);

    #[test]
    fn event_recorder_captures_triggered_events_idempotently() {
        let mut harness = TestApp::default()
            .with_plugin(EventRecorderPlugin::<SampleEvent>::default())
            .with_plugin(EventRecorderPlugin::<SampleEvent>::default());
        harness.world_mut().trigger(SampleEvent(1));
        harness.world_mut().trigger(SampleEvent(2));
        assert_eq!(
            harness.assert_resource::<EventRecorder<SampleEvent>>().0,
            vec![SampleEvent(1), SampleEvent(2)]
        );
    }
}
