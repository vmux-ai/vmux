use std::any::type_name;
use std::error::Error;
use std::fmt;
use std::panic::{self, AssertUnwindSafe};
use std::thread;
use std::time::{Duration, Instant};

use bevy_app::{App as BevyApp, Plugin};
use bevy_ecs::message::{Message, Messages};
use bevy_ecs::prelude::{ChildOf, Commands, Component, Entity, On, Query, Resource, With, World};
use vmux_api::UiEventPermissions;
use vmux_api::page::{UiPermissionCheck, UiPermissionQuery};
use vmux_ecs::{
    OperationBundle, OperationState, PageMetadata, UiEmitEvent, UiIpcBlocked, UiIpcEpoch,
    UiIpcGeneration, UiIpcNavigationRevision, UiIpcPlugin, UiIpcReady,
};
use vmux_time::{Clock, ClockAdvanced};

pub use ambiguity::{ScheduleAmbiguityPlugin, ScheduleAmbiguityReport};
pub use budget::{
    PerfBudget, PerfBudgetKind, PerfBudgetPlugin, PerfSample, PerfSampleHistory, PerfViolation,
};
pub use clock::FakeClockPlugin;
pub use core_plugins::TestCorePlugins;
pub use dom::{
    DomAttr, DomAttrAssertion, DomClick, DomClickRequest, DomCount, DomError, DomExistsAssertion,
    DomInteractionLog, DomMissingAssertion, DomNode, DomPressKey, DomPressKeyRequest, DomSelection,
    DomSnapshot, DomText, DomTextAssertion, DomTypeText, DomTypeTextRequest, DomWait,
    TestDomDriverPlugin,
};
pub use event_recorder::{EventRecorder, EventRecorderPlugin};
pub use golden::{
    GoldenDiffPlugin, GoldenDiffReport, GoldenError, GoldenImageCheck, GoldenImageDiffOutcome,
    GoldenImageDiffRequest, GoldenMode, GoldenTextCheck, GoldenTextDiff, GoldenTextDiffOutcome,
    GoldenTextDiffRequest, GoldenTolerance, RgbaImage,
};
pub use harness::App;
#[cfg(feature = "http-bridge")]
pub use http_bridge::{HttpApp, HttpBridge, HttpBridgePollJson, HttpBridgeResponse};
pub use leak::{EntityLeakAssertion, EntityLeakCheck};
pub use message_recorder::{MessageRecorder, MessageRecorderPlugin};
pub use mock_http::{MockHttpReply, MockHttpRequests, MockHttpServer, ReceivedMockHttpRequest};
pub use page_harness::PageHandle;
pub use replay::{
    REPLAY_SCRIPT_VERSION, ReplayCompleted, ReplayScript, ReplayScriptError, ReplayScriptRon,
    ReplayTracePlugin, TraceClock, TracePlayer, TraceRecorder, TraceStep,
};
pub use temp_dir::{TempDir, TempDirEnvironment, TempDirPlugin, TestDirError};
pub use ui_recorder::{RecordedUiState, UiStateRecorderPlugin};
pub use vmux_api as api;
pub use wake::JobWake;

mod ambiguity;
pub mod budget;
mod clock;
mod core_plugins;
mod dom;
mod event_recorder;
mod golden;
mod harness;
#[cfg(feature = "http-bridge")]
mod http_bridge;
mod leak;
mod message_recorder;
mod mock_http;
mod page_harness;
pub mod replay;
mod temp_dir;
mod ui_recorder;
mod wake;

pub struct TestPagePlugin;

impl Plugin for TestPagePlugin {
    fn build(&self, app: &mut BevyApp) {
        app.add_observer(capture_emit);
    }

    fn finish(&self, app: &mut BevyApp) {
        assert!(
            app.is_plugin_added::<UiIpcPlugin>(),
            "TestPagePlugin requires UiIpcPlugin"
        );
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[require(
    UiIpcGeneration,
    UiIpcNavigationRevision,
    UiIpcEpoch,
    UiIpcReady,
    TestPageSequence
)]
pub struct Page;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
struct TestPageSequence(u64);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct RecordedEmit {
    pub sequence: u64,
    pub id: &'static str,
    pub payload: Vec<u8>,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PageReject;

fn capture_emit(
    trigger: On<UiEmitEvent>,
    mut pages: Query<
        (
            &UiIpcGeneration,
            &UiIpcNavigationRevision,
            &UiIpcEpoch,
            &PageMetadata,
            &mut TestPageSequence,
        ),
        (With<Page>, With<UiIpcReady>),
    >,
    blocked: Query<(), With<UiIpcBlocked>>,
    rejected: Query<(), With<PageReject>>,
    permissions: Query<&UiEventPermissions>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let entity = event.target;
    if blocked.contains(entity) {
        return;
    }
    let Ok((generation, revision, epoch, metadata, mut seq)) = pages.get_mut(entity) else {
        return;
    };
    if !(event.generation == generation.0
        && event.navigation_revision == revision.0
        && event.ipc_epoch == epoch.0
        && generation.0 != 0
        && revision.0 != 0
        && epoch.0 != 0)
    {
        return;
    }
    if !bool::from(UiPermissionCheck(
        UiPermissionQuery {
            page_url: &metadata.url,
            permission: event.permission,
        },
        permissions.iter(),
    )) {
        return;
    }
    seq.0 = seq.0.saturating_add(1);
    commands.spawn((
        RecordedEmit {
            sequence: seq.0,
            id: event.id,
            payload: event.payload.as_ref().to_vec(),
        },
        ChildOf(entity),
    ));
    if !rejected.contains(entity) {
        event.receipt.mark_delivered();
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TestHarnessError {
    CompositionPanicked(String),
    NonStringCompositionPanic,
    TickLimitExceeded { max_ticks: usize },
    TimeoutExceeded { timeout: Duration, ticks: usize },
}

impl fmt::Display for TestHarnessError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CompositionPanicked(message) => formatter.write_str(message),
            Self::NonStringCompositionPanic => {
                formatter.write_str("non-string composition failure")
            }
            Self::TickLimitExceeded { max_ticks } => {
                write!(
                    formatter,
                    "condition not satisfied within {max_ticks} ticks"
                )
            }
            Self::TimeoutExceeded { timeout, ticks } => write!(
                formatter,
                "condition not satisfied within {timeout:?} ({ticks} ticks)"
            ),
        }
    }
}

impl Error for TestHarnessError {}

pub struct Driver<'a>(pub &'a mut BevyApp);

impl Driver<'_> {
    pub fn init_harness(&mut self, initial_unix_millis: i64) -> Clock {
        let clock = Clock::from(initial_unix_millis);
        self.0.insert_resource(clock.clone());
        self.0.add_plugins(TestCorePlugins);
        clock
    }

    pub fn try_finish_composition(&mut self) -> Result<(), TestHarnessError> {
        let result = panic::catch_unwind(AssertUnwindSafe(|| self.0.finish()));
        match result {
            Ok(()) => {
                self.0.cleanup();
                Ok(())
            }
            Err(err) => Err(err
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| err.downcast_ref::<&str>().map(|s| (*s).to_string()))
                .map_or(
                    TestHarnessError::NonStringCompositionPanic,
                    TestHarnessError::CompositionPanicked,
                )),
        }
    }

    pub fn tick(&mut self) {
        self.0.update();
    }

    pub fn update_n(&mut self, frames: usize) {
        for _ in 0..frames {
            self.0.update();
        }
    }

    pub fn advance(&mut self, duration: Duration) {
        if let Some(clock) = self.0.world().get_resource::<Clock>().cloned() {
            let _ = ClockAdvanced::from((&*clock, duration));
        }
        self.0.update();
    }

    pub fn tick_until(
        &mut self,
        max_ticks: usize,
        mut predicate: impl FnMut(&World) -> bool,
    ) -> Result<usize, TestHarnessError> {
        for tick in 1..=max_ticks {
            self.0.update();
            if predicate(self.0.world()) {
                return Ok(tick);
            }
        }
        Err(TestHarnessError::TickLimitExceeded { max_ticks })
    }

    pub fn drive_until(
        &mut self,
        timeout: Duration,
        mut predicate: impl FnMut(&World) -> bool,
    ) -> Result<usize, TestHarnessError> {
        let deadline = Instant::now() + timeout;
        let mut ticks = 0usize;
        loop {
            self.0.update();
            ticks += 1;
            if predicate(self.0.world()) {
                return Ok(ticks);
            }
            if Instant::now() >= deadline {
                return Err(TestHarnessError::TimeoutExceeded { timeout, ticks });
            }
            thread::sleep(Duration::from_millis(1));
        }
    }

    pub fn assert_resource<R: Resource>(&self) -> &R {
        self.0
            .world()
            .get_resource::<R>()
            .unwrap_or_else(|| panic!("expected resource `{}`", type_name::<R>()))
    }

    pub fn drain_messages<M: Message>(&mut self) -> Vec<M> {
        self.0
            .world_mut()
            .get_resource_mut::<Messages<M>>()
            .map(|mut messages| messages.drain().collect())
            .unwrap_or_default()
    }

    pub fn spawn_operation(&mut self, kind: &'static str) -> Entity {
        self.0.world_mut().spawn(OperationBundle::named(kind)).id()
    }

    pub fn operation_state(&self, operation: Entity) -> Option<OperationState> {
        self.0.world().get::<OperationState>(operation).cloned()
    }

    pub fn assert_operation(&self, operation: Entity, expected: OperationState) {
        assert_eq!(self.operation_state(operation), Some(expected));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::prelude::Query;
    use vmux_api::BinEvent;
    use vmux_ecs::{
        OperationCompleted, OperationState, UiEvent, UiIpcEventPlugin, UiStatePlugin, UiStateWriter,
    };

    #[vmux_api::ui_state(Default, Eq)]
    struct DemoUiState {
        value: i32,
    }

    #[vmux_api::ui_event(Eq)]
    struct DemoIncrement {
        delta: i32,
    }

    #[derive(Component, Default)]
    struct Counter(i32);

    fn handle_increment(
        trigger: On<UiEvent<DemoIncrement>>,
        mut counters: Query<&mut Counter>,
        mut writer: UiStateWriter<DemoUiState>,
    ) {
        let page = trigger.event().page;
        if let Ok(mut counter) = counters.get_mut(page) {
            counter.0 += trigger.event().delta;
            writer.push(page, DemoUiState { value: counter.0 });
        }
    }

    #[test]
    fn test_driver_handles_ui_events_ui_state_clock_and_operations() {
        let mut app = BevyApp::new();
        let clock = Driver(&mut app).init_harness(1_700_000_000_000);
        app.add_plugins((
            UiStatePlugin::<DemoUiState>::default(),
            UiIpcEventPlugin::<DemoIncrement>::default(),
        ))
        .add_observer(handle_increment);

        let page = PageHandle::spawn(
            &mut app,
            "app://demo/",
            &[DemoUiState::PERMISSION, DemoIncrement::PERMISSION],
        );
        app.world_mut().entity_mut(page.0).insert(Counter(0));

        page.send_event(&mut app, &DemoIncrement { delta: 5 });
        let ticks = Driver(&mut app)
            .tick_until(5, |world| {
                world.get::<Counter>(page.0).is_some_and(|c| c.0 == 5)
            })
            .unwrap();
        assert_eq!(ticks, 1);
        assert_eq!(
            page.last_state::<DemoUiState>(&mut app),
            Some(DemoUiState { value: 5 })
        );

        Driver(&mut app).advance(Duration::from_secs(2));
        assert_eq!(i64::from(&*clock), 1_700_000_002_000);

        let op = Driver(&mut app).spawn_operation("demo.work");
        app.world_mut().trigger(OperationCompleted {
            entity: op,
            result: Ok(()),
        });
        Driver(&mut app).assert_operation(op, OperationState::Succeeded);
    }

    #[test]
    fn test_page_reject_defers_delivery_for_retry_testing() {
        let mut app = BevyApp::new();
        Driver(&mut app).init_harness(1_700_000_000_000);
        app.add_plugins(UiStatePlugin::<DemoUiState>::default());
        let page = PageHandle::spawn(&mut app, "app://retry/", &[DemoUiState::PERMISSION]);
        app.world_mut().entity_mut(page.0).insert(PageReject);
        app.world_mut()
            .trigger(vmux_ecs::UiStateWrite::<DemoUiState>::from_event(
                page.0,
                &DemoUiState { value: 9 },
            ));
        Driver(&mut app).tick();
        assert_eq!(page.state_frames::<DemoUiState>(&mut app).len(), 1);

        app.world_mut().entity_mut(page.0).remove::<PageReject>();
        Driver(&mut app).tick();
        assert_eq!(page.state_frames::<DemoUiState>(&mut app).len(), 2);
        assert_eq!(
            page.last_state::<DemoUiState>(&mut app),
            Some(DemoUiState { value: 9 })
        );
    }

    #[test]
    fn try_finish_composition_reports_panics_as_err() {
        struct FailingPlugin;
        impl Plugin for FailingPlugin {
            fn build(&self, _app: &mut BevyApp) {}
            fn finish(&self, _app: &mut BevyApp) {
                panic!("incompatible composition");
            }
        }
        let mut app = BevyApp::new();
        app.add_plugins(FailingPlugin);
        let error = Driver(&mut app).try_finish_composition().unwrap_err();
        assert!(error.to_string().contains("incompatible composition"));
    }
}
