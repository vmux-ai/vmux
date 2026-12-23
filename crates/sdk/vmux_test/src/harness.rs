use std::time::Duration;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::{Entity, World};
use rkyv::api::high::{HighDeserializer, HighSerializer, HighValidator};
use rkyv::bytecheck::CheckBytes;
use rkyv::ser::allocator::ArenaHandle;
use rkyv::util::AlignedVec;
use vmux_api::{UiEvent as UiEventContract, UiState as UiStateContract, UiStateFrame};

use crate::{RecordedUiState, TestAppExt, TestHarnessError, UiStateRecorderPlugin};

pub struct TestApp {
    pub app: App,
}

impl TestApp {
    pub fn new(start_unix_millis: i64) -> Self {
        let mut app = App::new();
        app.init_test_harness(start_unix_millis);
        Self { app }
    }

    pub fn with_plugin(mut self, plugin: impl Plugin) -> Self {
        self.app.add_plugins(plugin);
        self
    }

    pub fn record_ui_state<S: UiStateContract>(mut self) -> Self {
        self.app.add_plugins(UiStateRecorderPlugin::<S>::default());
        self
    }

    pub fn spawn_page(
        &mut self,
        url: &'static str,
        permissions: &'static [&'static str],
    ) -> Entity {
        self.app.spawn_test_page(url, permissions)
    }

    pub fn update(&mut self) {
        self.app.update();
    }

    pub fn advance(&mut self, duration: Duration) {
        self.app.advance(duration);
    }

    pub fn tick_until(
        &mut self,
        max_ticks: usize,
        predicate: impl FnMut(&World) -> bool,
    ) -> Result<usize, TestHarnessError> {
        self.app.tick_until(max_ticks, predicate)
    }

    pub fn send_ui_event<E>(&mut self, page: Entity, event: &E)
    where
        E: UiEventContract
            + for<'a> rkyv::Serialize<
                HighSerializer<AlignedVec, ArenaHandle<'a>, rkyv::rancor::Error>,
            >,
    {
        self.app.send_test_ui_event(page, event);
        self.app.update();
    }

    pub fn last_ui_state<S>(&mut self, page: Entity) -> Option<S>
    where
        S: UiStateContract,
        UiStateFrame<S, S::Update>: rkyv::Archive,
        <UiStateFrame<S, S::Update> as rkyv::Archive>::Archived: rkyv::Deserialize<UiStateFrame<S, S::Update>, HighDeserializer<rkyv::rancor::Error>>
            + for<'a> CheckBytes<HighValidator<'a, rkyv::rancor::Error>>,
    {
        self.app.last_ui_state::<S>(page)
    }

    pub fn recorded_ui_state<S: UiStateContract>(&self, page: Entity) -> Option<&S::Update> {
        let recorded = self.app.world().get_resource::<RecordedUiState<S>>()?;
        recorded
            .writes
            .iter()
            .rev()
            .find(|(target, _)| *target == page)
            .map(|(_, update)| update)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::prelude::{On, ResMut, Resource};
    use vmux_api::BinEvent;
    use vmux_ecs::{UiEvent, UiPlugin, UiStateWriter};
    use vmux_time::Clock;

    #[vmux_api::ui_state(Default, Eq)]
    struct HarnessCounterState {
        value: i32,
    }

    #[vmux_api::ui_event(Eq)]
    struct HarnessBumpEvent {
        delta: i32,
    }

    #[derive(Resource, Default)]
    struct CounterTotal(i32);

    struct HarnessCounterPlugin;

    impl Plugin for HarnessCounterPlugin {
        fn build(&self, app: &mut App) {
            app.init_resource::<CounterTotal>()
                .add_plugins(UiPlugin::<HarnessCounterState, HarnessBumpEvent>::default())
                .add_observer(on_bump);
        }
    }

    fn on_bump(
        trigger: On<UiEvent<HarnessBumpEvent>>,
        mut total: ResMut<CounterTotal>,
        mut writer: UiStateWriter<HarnessCounterState>,
    ) {
        total.0 += trigger.event().delta;
        writer.push(trigger.event().page, HarnessCounterState { value: total.0 });
    }

    #[test]
    fn test_app_harness_drives_fake_clock_ui_events_and_state_recording() {
        let mut harness = TestApp::new(10_000)
            .with_plugin(HarnessCounterPlugin)
            .record_ui_state::<HarnessCounterState>();
        let page = harness.spawn_page(
            "app://counter/",
            &[
                HarnessCounterState::PERMISSION,
                HarnessBumpEvent::PERMISSION,
            ],
        );
        harness.advance(Duration::from_secs(2));
        assert_eq!(
            harness.app.world().resource::<Clock>().unix_millis(),
            12_000
        );

        harness.send_ui_event(page, &HarnessBumpEvent { delta: 5 });
        let latest = harness
            .last_ui_state::<HarnessCounterState>(page)
            .expect("emitted state");
        assert_eq!(latest.value, 5);
        assert_eq!(
            harness.recorded_ui_state::<HarnessCounterState>(page),
            Some(&HarnessCounterState { value: 5 })
        );
    }
}
