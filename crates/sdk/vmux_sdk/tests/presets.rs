use vmux_sdk::prelude::*;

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

    let err: Result<(), BevyError> = Err::<(), std::io::Error>(std::io::Error::other("boom"))
        .context("probe")
        .map_severity(|_| Severity::Warning);
    assert!(err.is_err());
    let _ = std::any::type_name::<Spawn<Counter>>();
    let _ = std::any::type_name::<SpawnIter<std::iter::Empty<Counter>>>();
    let _ = std::any::type_name::<SpawnWith<fn()>>();
    let _ = std::any::type_name::<WithOneRelated>();
    let _ = std::any::type_name::<WithRelated<std::iter::Empty<Entity>>>();
    let _ = std::any::type_name::<ContiguousRef<'_, Counter>>();
    let _ = std::any::type_name::<ContiguousMut<'_, Counter>>();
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
    app.add_plugins((MinimalPlugins, vmux_sdk::task::TaskPlugin::<u32>::default()));
    app.update();
    assert!(app.is_plugin_added::<vmux_sdk::task::TaskPlugin<u32>>());
    let _token = vmux_sdk::task::TaskToken::default();
}

#[cfg(feature = "jobs")]
#[test]
fn unified_task_facade_exposes_blocking_job_primitives_alongside_job_module() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, vmux_sdk::task::JobsPlugin));
    app.update();
    assert!(app.is_plugin_added::<vmux_sdk::job::JobsPlugin>());
    assert!(
        app.world()
            .contains_resource::<vmux_sdk::task::BlockingRuntime>()
    );
    let _lane = vmux_sdk::task::Lane::Short;
    let _set = vmux_sdk::task::JobSet::Collect;
    let _token = vmux_sdk::task::CancelToken::none();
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
        vmux_sdk::task::JobsPlugin,
        vmux_sdk::query::QueryRuntimePlugin,
    ));
    app.update();

    assert!(app.is_plugin_added::<DesktopPlugin>());
    assert!(app.is_plugin_added::<MenuPlugin>());
    assert!(app.is_plugin_added::<vmux_sdk::window::DisplayRelocationPlugin>());
    assert_eq!(
        app.world_mut()
            .query::<&WindowHostConfig>()
            .single(app.world())
            .expect("single WindowHostConfig")
            .title,
        "Desktop Preset"
    );
    assert_eq!(
        std::any::type_name::<vmux_sdk::ecs::UiReceiveRaw>(),
        std::any::type_name::<vmux_sdk::ecs::ui::UiReceiveRaw>()
    );
    assert_eq!(
        std::any::type_name::<vmux_sdk::ecs::UiIpcBlocked>(),
        std::any::type_name::<vmux_sdk::ecs::ui::UiIpcBlocked>()
    );
    assert_eq!(
        std::any::type_name::<vmux_sdk::ecs::RegisteredUiPermissions>(),
        std::any::type_name::<vmux_sdk::ecs::ui::RegisteredUiPermissions>()
    );
    let _ = std::any::type_name::<vmux_sdk::clipboard::Clipboard>();
    let _ = std::any::type_name::<vmux_sdk::watch::FileWatchPlugin>();
    let _ = std::any::type_name::<vmux_sdk::store::StorePath>();
    let _ = std::any::type_name::<vmux_sdk::query::QueryFetchPending<Counter>>();
    let _ = use_ui_state::<PresetUiState>;
}

#[cfg(feature = "server")]
#[test]
fn server_preset_composes_http_quic_runner_store_and_jobs() {
    let mut app = App::new();
    app.add_plugins((ServerPlugins, vmux_sdk::task::JobsPlugin));
    app.update();

    assert!(app.is_plugin_added::<vmux_sdk::http::HttpServerPlugin>());
    assert!(app.is_plugin_added::<vmux_sdk::quic::QuicServerPlugin>());
    assert!(app.is_plugin_added::<HeadlessRunnerPlugin>());
    assert!(app.is_plugin_added::<vmux_sdk::task::JobsPlugin>());
    let _ = std::any::type_name::<vmux_sdk::store::StorePath>();
}

#[cfg(feature = "web")]
#[test]
fn web_preset_composes_http_runner_ui_and_web_plugin() {
    let mut app = App::new();
    app.add_plugins(ServerPlugins);
    app.update();

    assert!(app.is_plugin_added::<vmux_sdk::http::HttpServerPlugin>());
    assert!(app.is_plugin_added::<HeadlessRunnerPlugin>());
    let _ = std::any::type_name::<WebPlugin>();
    let _ = std::any::type_name::<vmux_sdk::ui::hooks::UiStateSnapshots>();
}

#[cfg(feature = "tui")]
#[test]
fn tui_preset_composes_ecs_runner_and_tui_dom() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, HeadlessRunnerPlugin::headless()));
    app.update();

    assert!(app.is_plugin_added::<HeadlessRunnerPlugin>());
    let _ = std::any::type_name::<vmux_sdk::tui_dom::TuiPlugin>();
}

#[cfg(feature = "mobile")]
#[test]
fn mobile_preset_composes_mobile_plugins() {
    let mut app = App::new();
    app.add_plugins(MobilePlugins.set(MobilePlugin::headless("Mobile Preset")));
    app.update();

    assert!(app.is_plugin_added::<MobilePlugin>());
}

#[cfg(feature = "host")]
#[test]
fn profile_alias_matches_host_module() {
    assert_eq!(
        std::any::type_name::<vmux_sdk::profile::ProfilePaths>(),
        std::any::type_name::<vmux_sdk::host::ProfilePaths>()
    );
}

#[cfg(feature = "test-harness")]
#[test]
fn test_alias_matches_testing_module() {
    assert_eq!(
        std::any::type_name::<vmux_sdk::test::TestApp>(),
        std::any::type_name::<vmux_sdk::testing::TestApp>()
    );
}
