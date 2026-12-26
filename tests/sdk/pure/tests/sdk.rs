use vmux_sdk::channel::ChannelSender;
use vmux_sdk::ecs::{UiReceiveRaw, UiSurface};
use vmux_sdk::prelude::*;

#[ui_state(Default, Eq)]
struct CounterState {
    count: i32,
}

#[ui_state_patch(Default)]
struct CounterPatch {
    count: Option<i32>,
}

#[ui_state(Default, Eq, patch = CounterPatch)]
struct PatchedCounter {
    count: i32,
}

impl vmux_sdk::api::UiStateProjection<CounterPatch> for PatchedCounter {
    fn apply(&mut self, patch: CounterPatch) {
        if let Some(count) = patch.count {
            self.count = count;
        }
    }
}

#[ui_event(Eq)]
struct CounterBump {
    delta: i32,
}

#[host_event(Eq)]
struct CounterNotice {
    message: String,
}

#[contract(Eq)]
struct CounterWire {
    label: String,
}

#[string_id]
pub struct CounterId(pub String);

#[system_set]
struct CounterSet;

#[component(default, copy)]
struct CounterValue(i32);

#[derive(Component)]
#[relationship(relationship_target = OwnedCounters)]
struct CounterOf(Entity);

#[derive(Component, Default)]
#[relationship_target(relationship = CounterOf)]
struct OwnedCounters(Vec<Entity>);

#[channels]
struct CounterChannels {
    ticks: ChannelSender<i32>,
}

#[store(Name)]
struct CounterStore;

#[phantom_default]
struct MarkerPlugin<T>(std::marker::PhantomData<fn() -> T>);

#[derive(Message, Clone)]
struct CounterSignal(i32);

#[derive(Resource, Default)]
struct ObservedCount(i32);

#[plugin(
    requires(OperationPlugin),
    messages(CounterSignal),
    resources(ObservedCount),
    ui_states(CounterState),
    ui_events(CounterBump),
    configure
)]
struct CounterFeaturePlugin;

impl CounterFeaturePlugin {
    fn configure(&self, app: &mut App) {
        app.add_observer(on_bump).add_systems(Update, apply_signal.in_set(CounterSet));
    }
}

fn on_bump(trigger: On<UiEvent<CounterBump>>, mut writer: MessageWriter<CounterSignal>) {
    writer.write(CounterSignal(trigger.event().delta));
}

fn apply_signal(mut signals: MessageReader<CounterSignal>, mut observed: ResMut<ObservedCount>) {
    for signal in signals.read() {
        observed.0 += signal.0;
    }
}

#[menu]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AppMenu {
    #[submenu("File")]
    #[item("Increment", id = "increment")]
    Increment,
}

#[test]
fn pure_sdk_consumer_bootstraps_and_expands_all_facade_macros_without_internal_deps() {
    let id = CounterId::new("primary");
    assert_eq!(id.as_str(), "primary");
    let wire = CounterWire {
        label: "ok".into(),
    };
    assert_eq!(wire.label, "ok");
    let _notice = CounterNotice {
        message: "ready".into(),
    };
    let patched = <PatchedCounter as vmux_sdk::api::UiState>::from_updates(
        None,
        vec![CounterPatch { count: Some(7) }],
    );
    assert_eq!(patched.count, 7);
    let _marker = MarkerPlugin::<String>::default();

    let mut app = App::new();
    app.add_plugins((
        DefaultPlugins.set(DesktopPlugin::headless("Pure SDK")),
        CounterFeaturePlugin,
        AppMenu::PLUGIN,
        SchemaPlugin::<CounterStore>::default(),
    ));
    CounterChannels::add_channels(&mut app);
    let (channels, receivers) = CounterChannels::open();
    channels.ticks.send(1).unwrap();
    app.world_mut().spawn(receivers);
    let owner = app.world_mut().spawn(CounterValue(0)).id();
    let child = app.world_mut().spawn(CounterOf(owner)).id();
    assert_eq!(app.world().get::<CounterOf>(child).unwrap().0, owner);

    let page = app
        .world_mut()
        .spawn(UiSurface::new(
            "app://counter/",
            "Counter",
            &[CounterState::PERMISSION, CounterBump::PERMISSION],
        ))
        .id();
    app.world_mut().write_message(UiReceiveRaw::from_event(
        page,
        "app://counter/",
        (1, 1, 1),
        &CounterBump { delta: 5 },
    ));
    app.update();
    assert_eq!(app.world().resource::<ObservedCount>().0, 5);
}
