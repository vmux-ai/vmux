use std::any::type_name;
use std::io;
use std::iter;

#[cfg(feature = "desktop")]
use vmux_sdk::clipboard;
#[cfg(feature = "desktop")]
use vmux_sdk::ecs;
#[cfg(feature = "desktop")]
use vmux_sdk::ecs::ui as ecs_ui;
#[cfg(any(feature = "server", feature = "web"))]
use vmux_sdk::http;
#[cfg(feature = "jobs")]
use vmux_sdk::job;
use vmux_sdk::prelude::*;
#[cfg(feature = "desktop")]
use vmux_sdk::query;
#[cfg(feature = "server")]
use vmux_sdk::quic;
#[cfg(any(feature = "desktop", feature = "server"))]
use vmux_sdk::store;
use vmux_sdk::task;
#[cfg(feature = "test")]
use vmux_sdk::test as sdk_test;
#[cfg(feature = "tui")]
use vmux_sdk::tui;
#[cfg(feature = "web")]
use vmux_sdk::ui::hooks as ui_hooks;
#[cfg(feature = "desktop")]
use vmux_sdk::watch;

#[derive(Component)]
struct Counter(i32);

#[derive(Component)]
struct Frozen;

#[derive(Resource, Default)]
struct ObservedTotal(i32);

#[derive(Message, Clone, Copy)]
struct Increment(i32);

#[derive(Event, Clone, Copy)]
struct Reset;

#[derive(EntityEvent, Clone, Copy)]
struct AdjustEntity {
    entity: Entity,
    delta: i32,
}

#[derive(SystemParam)]
struct CounterRead<'w, 's> {
    counters: Query<'w, 's, &'static Counter, Without<Frozen>>,
}

#[derive(QueryData)]
struct CounterView {
    name: &'static Name,
    counter: &'static Counter,
}

fn spawn_counter(mut commands: Commands) {
    commands.spawn((Name::new("root"), Counter(1), children![Name::new("child")]));
}

fn apply_increments(
    mut reader: PopulatedMessageReader<Increment>,
    mut counters: Query<&mut Counter, Without<Frozen>>,
    mut seen: Local<usize>,
) {
    for event in reader.read() {
        *seen += 1;
        for mut counter in &mut counters {
            counter.0 += event.0;
        }
    }
}

fn observe_total(
    read: CounterRead,
    _views: Populated<CounterView, Changed<Counter>>,
    parents: Query<&Children, With<Counter>>,
    mut total: ResMut<ObservedTotal>,
) {
    let sum: i32 = read.counters.iter().map(|c| c.0).sum();
    total.0 = sum
        + parents
            .iter()
            .map(|children| children.len() as i32)
            .sum::<i32>();
}

fn on_reset(_trigger: On<Reset>, mut counters: Query<&mut Counter>) {
    for mut counter in &mut counters {
        counter.0 = 0;
    }
}

fn on_adjust_entity(trigger: On<AdjustEntity>, mut counters: Query<&mut Counter>) {
    if let Ok(mut counter) = counters.get_mut(trigger.event().entity) {
        counter.0 += trigger.event().delta;
    }
}

#[test]
fn curated_prelude_provides_everyday_bevy_ecs_types_without_direct_bevy_ecs_import() {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .init_resource::<ObservedTotal>()
        .add_message::<Increment>()
        .add_systems(Startup, spawn_counter)
        .add_systems(Update, (apply_increments, observe_total).chain())
        .add_observer(on_reset)
        .add_observer(on_adjust_entity);
    app.update();

    assert_eq!(app.world().resource::<ObservedTotal>().0, 2);

    app.world_mut().write_message(Increment(4));
    app.update();
    assert_eq!(app.world().resource::<ObservedTotal>().0, 6);

    let root = app
        .world_mut()
        .query_filtered::<Entity, With<Counter>>()
        .single(app.world())
        .expect("single root counter");
    app.world_mut().trigger(AdjustEntity {
        entity: root,
        delta: 3,
    });
    app.update();
    assert_eq!(app.world().resource::<ObservedTotal>().0, 9);

    app.world_mut().trigger(Reset);
    app.update();
    assert_eq!(app.world().resource::<ObservedTotal>().0, 1);
}

#[derive(Resource)]
struct OptionalGate;

#[derive(Resource, Default)]
struct IdiomProbe {
    gate_runs: usize,
    active_labels: Vec<String>,
    all_count: usize,
}

fn probe_gated(
    _gate: If<Res<OptionalGate>>,
    active: Query<NameOrEntity, With<Counter>>,
    all: Query<Entity, (With<Counter>, Allow<Disabled>)>,
    mut probe: ResMut<IdiomProbe>,
) -> EcsResult {
    probe.gate_runs += 1;
    probe.active_labels = active.iter().map(|label| label.to_string()).collect();
    probe.all_count = all.iter().count();
    let _: Result<(), &'static str> = Ok(());
    Ok(())
}

#[test]
fn prelude_exposes_bevy_020_idioms_without_result_collision() {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .init_resource::<IdiomProbe>()
        .add_systems(Update, probe_gated);
    app.world_mut().spawn((Name::new("visible"), Counter(1)));
    app.world_mut()
        .spawn((Name::new("archived"), Counter(2), Disabled));

    app.update();
    assert_eq!(app.world().resource::<IdiomProbe>().gate_runs, 0);

    app.insert_resource(OptionalGate);
    app.update();
    let probe = app.world().resource::<IdiomProbe>();
    assert_eq!(probe.gate_runs, 1);
    assert_eq!(probe.active_labels, vec!["visible"]);
    assert_eq!(probe.all_count, 2);

    let err: Result<(), BevyError> = Err::<(), io::Error>(io::Error::other("boom"))
        .context("probe")
        .map_severity(|_| Severity::Warning);
    assert!(err.is_err());
    let _ = type_name::<Spawn<Counter>>();
    let _ = type_name::<SpawnIter<iter::Empty<Counter>>>();
    let _ = type_name::<SpawnWith<fn()>>();
    let _ = type_name::<WithOneRelated>();
    let _ = type_name::<WithRelated<iter::Empty<Entity>>>();
    let _ = type_name::<ContiguousRef<'_, Counter>>();
    let _ = type_name::<ContiguousMut<'_, Counter>>();
    fn _assert_traits<
        T: Template + FromTemplate,
        P: EventPattern,
        S: ObserverSystemExt<Reset, ()>,
    >() {
    }
}

#[derive(Component, Clone, Default)]
struct AliasedState;

#[derive(Resource, Clone, Default)]
struct AliasedConfig;

#[test]
fn prelude_and_root_expose_ergonomic_ecs_bound_trait_aliases() {
    fn require_data<T: EcsData>() {}
    fn require_value<T: EcsValue>() {}
    fn require_key<T: EcsKey>() {}
    fn require_component<T: EcsComponent>() {}
    fn require_resource<T: EcsResource>() {}
    fn require_root_aliases<
        D: vmux_sdk::EcsData,
        V: vmux_sdk::EcsValue,
        K: vmux_sdk::EcsKey,
        C: vmux_sdk::EcsComponent,
        R: vmux_sdk::EcsResource,
    >() {
    }

    require_data::<Counter>();
    require_value::<String>();
    require_key::<String>();
    require_component::<AliasedState>();
    require_resource::<AliasedConfig>();
    require_root_aliases::<Counter, String, u64, AliasedState, AliasedConfig>();
}

#[test]
fn unified_task_facade_exposes_async_primitives() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, task::TaskPlugin::<u32>::default()));
    app.update();
    assert!(app.is_plugin_added::<task::TaskPlugin<u32>>());
    let _token = task::TaskToken::default();
}

#[cfg(feature = "jobs")]
#[test]
fn unified_task_facade_exposes_blocking_job_primitives_alongside_job_module() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, task::JobsPlugin));
    app.update();
    assert!(app.is_plugin_added::<job::JobsPlugin>());
    assert!(app.world().contains_resource::<task::WorkerRuntime>());
    let _lane = task::Lane::Short;
    let _set = task::JobSet::Collect;
    let _token = task::CancelToken::default();
}

#[cfg(feature = "desktop")]
#[ui_state(Default, Eq)]
struct PresetUiState {
    count: i32,
}

#[cfg(feature = "desktop")]
#[test]
fn desktop_preset_composes_window_ui_menu_query_store_clipboard_and_watch() {
    let mut app = App::new();
    app.add_plugins((
        WindowPlugins::titled("Desktop Preset")
            .size(800, 600)
            .headless(),
        task::JobsPlugin,
        query::QueryRuntimePlugin,
    ));
    app.update();

    assert!(app.is_plugin_added::<DesktopPlugin>());
    assert!(app.is_plugin_added::<MenuPlugin>());
    assert!(app.is_plugin_added::<WindowPlugin>());
    assert_eq!(
        app.world_mut()
            .query::<&WindowHostConfig>()
            .single(app.world())
            .expect("single WindowHostConfig")
            .title,
        "Desktop Preset"
    );
    assert_eq!(
        type_name::<ecs::UiReceiveRaw>(),
        type_name::<ecs_ui::UiReceiveRaw>()
    );
    assert_eq!(
        type_name::<ecs::UiIpcBlocked>(),
        type_name::<ecs_ui::UiIpcBlocked>()
    );
    assert_eq!(
        type_name::<ecs::RegisteredUiPermissions>(),
        type_name::<ecs_ui::RegisteredUiPermissions>()
    );
    let _ = type_name::<clipboard::Clipboard>();
    let _ = type_name::<watch::FileWatchPlugin>();
    let _ = type_name::<store::StorePath>();
    let _ = type_name::<query::FetchPending<Counter>>();
    let _ = use_ui_state::<PresetUiState>;
}

#[cfg(feature = "server")]
#[test]
fn server_preset_composes_http_quic_runner_store_and_jobs() {
    let mut app = App::new();
    app.add_plugins((ServerPlugins, task::JobsPlugin));
    app.update();

    assert!(app.is_plugin_added::<http::HttpServerPlugin>());
    assert!(app.is_plugin_added::<quic::QuicServerPlugin>());
    assert!(app.is_plugin_added::<RunnerPlugin>());
    assert!(app.is_plugin_added::<task::JobsPlugin>());
    let _ = type_name::<store::StorePath>();
}

#[cfg(feature = "web")]
#[test]
fn web_preset_composes_http_runner_ui_and_web_plugin() {
    let mut app = App::new();
    app.add_plugins(ServerPlugins);
    app.update();

    assert!(app.is_plugin_added::<http::HttpServerPlugin>());
    assert!(app.is_plugin_added::<RunnerPlugin>());
    let _ = type_name::<WebPlugin>();
    let _ = type_name::<ui_hooks::UiStateSnapshots>();
}

#[cfg(feature = "tui")]
#[test]
fn tui_preset_composes_ecs_runner_and_tui_dom() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, RunnerPlugin::headless()));
    app.update();

    assert!(app.is_plugin_added::<RunnerPlugin>());
    let _ = type_name::<tui::TuiPlugin>();
}

#[cfg(feature = "mobile")]
#[test]
fn mobile_preset_composes_mobile_plugins() {
    let mut app = App::new();
    app.add_plugins(MobilePlugins.set(MobilePagePlugin::from(MobileConfig {
        title: "Mobile Preset".into(),
        headless: true,
        ..Default::default()
    })));
    app.update();

    assert!(app.is_plugin_added::<MobilePagePlugin>());
}

#[cfg(feature = "test")]
#[test]
fn test_module_exposes_test_app() {
    let _ = type_name::<sdk_test::App>();
}
