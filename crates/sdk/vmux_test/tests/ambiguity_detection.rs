use bevy_app::{App, Last, PluginGroup, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ScheduleLabel;
use serde::{Deserialize, Serialize};
use vmux_channel::AsyncChannelPlugin;
use vmux_db::DbPlugin;
use vmux_ecs::{PrimitivesPlugin, ShutdownSet};
use vmux_job::{BlockingTaskPlugin, JobsPlugin};
use vmux_store::{AutoSavePlugin, AutoSaveSet, DocumentPlugin, PageViewPrefsPlugin};
use vmux_task::{IoTaskPlugin, TaskPlugin};
use vmux_test::{ScheduleAmbiguityPlugin, ScheduleAmbiguityReport, TestApp, TestCorePlugins};
use vmux_time::{DeadlinePlugin, RateLimitPlugin, TimePlugin};

#[derive(Resource, Default)]
struct SharedCounter(u32);

#[derive(Component, Default)]
struct TrackedFlag(bool);

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum OrderedStage {
    Write,
    Read,
}

#[derive(ScheduleLabel, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct CustomProbeSchedule;

fn increment_counter(mut counter: ResMut<SharedCounter>) {
    counter.0 += 1;
}

fn double_counter(mut counter: ResMut<SharedCounter>) {
    counter.0 *= 2;
}

fn read_counter(counter: Res<SharedCounter>) {
    let _ = counter.0;
}

fn flip_flag(mut query: Query<&mut TrackedFlag>) {
    for mut flag in &mut query {
        flag.0 = !flag.0;
    }
}

fn inspect_flag(query: Query<&TrackedFlag>) {
    let _ = query.iter().count();
}

#[derive(Component, Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct ProbeDocument {
    title: String,
}

#[derive(Component, Clone, Default, Debug)]
struct ProbeTaskOutput;

#[derive(Message, Clone, Debug)]
struct ProbeChannelMessage;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
struct ProbeKey;

#[test]
fn detects_unsequenced_write_write_conflict() {
    let mut app = App::new();
    app.init_resource::<SharedCounter>()
        .add_systems(Update, (increment_counter, double_counter));

    let errors = ScheduleAmbiguityReport::try_from(&mut app).expect_err("write-write conflict");
    assert_eq!(errors.len(), 1);
    assert!(errors[0].contains("Update"));
    assert!(errors[0].contains("SharedCounter"));
}

#[test]
fn detects_unsequenced_read_write_conflicts_for_resources_and_components() {
    let mut resource_app = App::new();
    resource_app
        .init_resource::<SharedCounter>()
        .add_systems(Update, (increment_counter, read_counter));
    let resource_errors = ScheduleAmbiguityReport::try_from(&mut resource_app)
        .expect_err("resource read-write conflict");
    assert!(resource_errors[0].contains("SharedCounter"));

    let mut component_app = App::new();
    component_app.add_systems(Update, (flip_flag, inspect_flag));
    let component_errors = ScheduleAmbiguityReport::try_from(&mut component_app)
        .expect_err("component read-write conflict");
    assert!(component_errors[0].contains("TrackedFlag"));
}

#[test]
fn detects_ambiguity_in_custom_schedule_and_after_raw_update() {
    let mut app = App::new();
    app.init_resource::<SharedCounter>()
        .add_systems(CustomProbeSchedule, (increment_counter, read_counter));
    app.world_mut().run_schedule(CustomProbeSchedule);

    let errors = ScheduleAmbiguityReport::try_from(&mut app)
        .expect_err("custom schedule conflict should be reported even after prior run");
    assert!(
        errors
            .iter()
            .any(|entry| entry.contains("CustomProbeSchedule"))
    );
}

#[test]
#[should_panic(expected = "conflicting data access")]
fn test_app_panics_on_unsequenced_write_write_conflict() {
    let mut harness = TestApp::new(1_000);
    harness
        .app
        .init_resource::<SharedCounter>()
        .add_systems(Update, (increment_counter, double_counter));
    harness.update();
}

#[test]
#[should_panic(expected = "conflicting data access")]
fn test_app_panics_on_unsequenced_read_write_conflict() {
    let mut harness = TestApp::new(1_000);
    harness
        .app
        .init_resource::<SharedCounter>()
        .add_systems(Update, (increment_counter, read_counter));
    harness.update();
}

#[test]
fn schedule_ambiguity_report_err_describes_conflict() {
    let mut app = App::new();
    app.init_resource::<SharedCounter>()
        .add_systems(Update, (increment_counter, read_counter));
    let errors = ScheduleAmbiguityReport::try_from(&mut app)
        .expect_err("read-write conflict must fail report");
    assert!(errors[0].contains("conflicting data access"));
}

#[test]
fn sequenced_systems_pass_with_before_chain_and_system_sets() {
    let mut before_app = TestApp::new(1_000);
    before_app.app.init_resource::<SharedCounter>().add_systems(
        Update,
        (increment_counter.before(read_counter), read_counter),
    );
    ScheduleAmbiguityReport::try_from(&mut before_app.app).expect("before() is unambiguous");
    before_app.update();

    let mut chain_app = TestApp::new(1_000);
    chain_app.app.init_resource::<SharedCounter>().add_systems(
        Update,
        (increment_counter, double_counter, read_counter).chain(),
    );
    ScheduleAmbiguityReport::try_from(&mut chain_app.app).expect("chain() is unambiguous");
    chain_app.update();

    let mut set_app = TestApp::new(1_000);
    set_app
        .app
        .init_resource::<SharedCounter>()
        .configure_sets(Update, (OrderedStage::Write, OrderedStage::Read).chain())
        .add_systems(Update, increment_counter.in_set(OrderedStage::Write))
        .add_systems(Update, read_counter.in_set(OrderedStage::Read));
    ScheduleAmbiguityReport::try_from(&mut set_app.app).expect("SystemSet chain is unambiguous");
    set_app.update();
}

#[test]
fn explicit_escape_hatches_allow_opted_out_ambiguities() {
    let mut ignored = App::new();
    ignored
        .init_resource::<SharedCounter>()
        .add_plugins(TestCorePlugins.set(ScheduleAmbiguityPlugin::IGNORE))
        .add_systems(Update, (increment_counter, read_counter));
    ignored.update();

    let mut relaxed = TestApp::new(1_000).with_plugin(ScheduleAmbiguityPlugin::IGNORE);
    relaxed
        .app
        .init_resource::<SharedCounter>()
        .add_systems(Update, (increment_counter, read_counter));
    relaxed.update();

    let mut allowed = TestApp::new(1_000);
    allowed
        .app
        .init_resource::<SharedCounter>()
        .allow_ambiguous_resource::<SharedCounter>()
        .add_systems(Update, (increment_counter, read_counter));
    ScheduleAmbiguityReport::try_from(&mut allowed.app).expect("allowed resource is unambiguous");
    allowed.update();
}

#[test]
fn core_sdk_plugins_have_zero_schedule_ambiguities() {
    let mut harness = TestApp::new(1_700_000_000_000);
    harness
        .app
        .add_plugins((
            DeadlinePlugin::<ProbeKey>::default(),
            RateLimitPlugin::<ProbeKey>::default(),
            AsyncChannelPlugin::<ProbeKey>::default(),
            AsyncChannelPlugin::message::<ProbeChannelMessage>(),
            TaskPlugin::<ProbeTaskOutput>::default(),
            IoTaskPlugin::<ProbeTaskOutput>::default(),
            DbPlugin,
            DocumentPlugin::<ProbeDocument>::default(),
            AutoSavePlugin::<ProbeKey>::default(),
            PageViewPrefsPlugin,
            JobsPlugin,
            BlockingTaskPlugin::<ProbeTaskOutput>::default(),
        ))
        .configure_sets(Last, ShutdownSet::Request.before(AutoSaveSet::Flush));

    assert!(harness.app.is_plugin_added::<TimePlugin>());
    assert!(harness.app.is_plugin_added::<PrimitivesPlugin>());
    ScheduleAmbiguityReport::try_from(&mut harness.app)
        .expect("core SDK plugins must have zero schedule ambiguities");
    harness.update();
}
