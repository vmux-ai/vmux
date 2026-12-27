use std::ops::{Deref, DerefMut};
use std::time::Duration;

use bevy_app::{App, Plugin, PluginGroup, Plugins};
use bevy_ecs::message::Message;
use bevy_ecs::prelude::{Entity, Resource, World};
use rkyv::api::high::{HighDeserializer, HighSerializer, HighValidator};
use rkyv::bytecheck::CheckBytes;
use rkyv::ser::allocator::ArenaHandle;
use rkyv::util::AlignedVec;
use vmux_api::{UiEvent as UiEventContract, UiState as UiStateContract, UiStateFrame};

use crate::{
    EntityLeakAssertion, FakeClockPlugin, RecordedUiState, ScheduleAmbiguityPlugin,
    TestCorePlugins, TestDriver, TestHarnessError, TestPageHandle, UiStateRecorderPlugin,
};

pub struct TestApp {
    pub app: App,
}

impl Default for TestApp {
    fn default() -> Self {
        Self::new(FakeClockPlugin::DEFAULT_UNIX_MILLIS)
    }
}

impl Deref for TestApp {
    type Target = App;

    fn deref(&self) -> &Self::Target {
        &self.app
    }
}

impl DerefMut for TestApp {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.app
    }
}

impl TestApp {
    pub fn new(start_unix_millis: i64) -> Self {
        let mut app = App::new();
        app.add_plugins((
            FakeClockPlugin::at(start_unix_millis),
            TestCorePlugins.set(ScheduleAmbiguityPlugin::ERROR),
        ));
        Self { app }
    }

    pub fn with_plugin(mut self, plugin: impl Plugin) -> Self {
        self.app.add_plugins(plugin);
        self
    }

    pub fn with_plugins<M>(mut self, plugins: impl Plugins<M>) -> Self {
        self.app.add_plugins(plugins);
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
        TestPageHandle::spawn(&mut self.app, url, permissions).0
    }

    pub fn send<M: Message>(&mut self, message: M) {
        self.app.world_mut().write_message(message);
        self.app.update();
    }

    pub fn update_n(&mut self, frames: usize) {
        TestDriver(&mut self.app).update_n(frames);
    }

    pub fn advance(&mut self, duration: Duration) {
        TestDriver(&mut self.app).advance(duration);
    }

    pub fn tick_until(
        &mut self,
        max_ticks: usize,
        predicate: impl FnMut(&World) -> bool,
    ) -> Result<usize, TestHarnessError> {
        TestDriver(&mut self.app).tick_until(max_ticks, predicate)
    }

    pub fn assert_no_leaks(&mut self, cycles: usize, cycle: impl FnMut(&mut App)) {
        let _ = EntityLeakAssertion::from((&mut self.app, cycles, cycle));
    }

    pub fn assert_resource<R: Resource>(&self) -> &R {
        self.app.world().get_resource::<R>().unwrap_or_else(|| {
            panic!(
                "expected resource `{}` to exist in test world",
                std::any::type_name::<R>()
            )
        })
    }

    pub fn drain_messages<M: Message>(&mut self) -> Vec<M> {
        TestDriver(&mut self.app).drain_messages::<M>()
    }

    pub fn send_ui_event<E>(&mut self, page: Entity, event: &E)
    where
        E: UiEventContract
            + for<'a> rkyv::Serialize<
                HighSerializer<AlignedVec, ArenaHandle<'a>, rkyv::rancor::Error>,
            >,
    {
        TestPageHandle(page).send_event(&mut self.app, event);
        self.app.update();
    }

    pub fn last_ui_state<S>(&mut self, page: Entity) -> Option<S>
    where
        S: UiStateContract,
        UiStateFrame<S, S::Update>: rkyv::Archive,
        <UiStateFrame<S, S::Update> as rkyv::Archive>::Archived: rkyv::Deserialize<UiStateFrame<S, S::Update>, HighDeserializer<rkyv::rancor::Error>>
            + for<'a> CheckBytes<HighValidator<'a, rkyv::rancor::Error>>,
    {
        TestPageHandle(page).last_state::<S>(&mut self.app)
    }

    pub fn recorded_ui_state<S: UiStateContract>(&self, page: Entity) -> Option<&S::Update> {
        let recorded = self
            .app
            .world()
            .iter_entities()
            .find_map(|entity| entity.get::<RecordedUiState<S>>())?;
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
    use bevy_app::Update;
    use bevy_ecs::message::{Message, MessageWriter};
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

    #[derive(Message, Debug, PartialEq, Eq)]
    struct FrameTicked(usize);

    #[derive(Resource, Default)]
    struct FrameCount(usize);

    fn advance_frame_count(mut count: ResMut<FrameCount>, mut writer: MessageWriter<FrameTicked>) {
        count.0 += 1;
        writer.write(FrameTicked(count.0));
    }

    struct HarnessCounterPlugin;

    impl Plugin for HarnessCounterPlugin {
        fn build(&self, app: &mut App) {
            app.init_resource::<CounterTotal>()
                .init_resource::<FrameCount>()
                .add_message::<FrameTicked>()
                .add_plugins(UiPlugin::<HarnessCounterState, HarnessBumpEvent>::default())
                .add_observer(on_bump)
                .add_systems(Update, advance_frame_count);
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
        assert_eq!(harness.assert_resource::<Clock>().unix_millis(), 12_000);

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

    #[test]
    fn test_app_tick_until_succeeds_and_reports_bound_exceeded() {
        let mut harness = TestApp::new(1_000).with_plugins((HarnessCounterPlugin,));
        let frames = harness
            .tick_until(5, |world| world.resource::<FrameCount>().0 == 3)
            .expect("frame count should reach 3");
        assert_eq!(frames, 3);
        assert_eq!(harness.assert_resource::<FrameCount>().0, 3);
        assert_eq!(
            harness.drain_messages::<FrameTicked>(),
            vec![FrameTicked(2), FrameTicked(3)]
        );
        assert!(harness.drain_messages::<FrameTicked>().is_empty());

        harness.update_n(2);
        assert_eq!(harness.assert_resource::<FrameCount>().0, 5);

        let error = harness
            .tick_until(2, |world| world.resource::<FrameCount>().0 == 100)
            .unwrap_err();
        assert_eq!(error, TestHarnessError::TickLimitExceeded { max_ticks: 2 });
    }
}
