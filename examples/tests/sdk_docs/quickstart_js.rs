use std::net::SocketAddr;

use bevy_ecs::prelude::*;
use vmux_sdk::ecs::UiIpcSet;
use vmux_sdk::prelude::*;

#[derive(Component)]
pub struct Counter;

#[derive(Component)]
pub struct Count(pub i32);

#[derive(Component)]
pub struct Locked;

#[ui_state(Default, Eq)]
pub struct CounterUiState {
    pub count: i32,
    pub locked: bool,
}

#[ui_event(Eq)]
pub struct IncrementCounter {
    pub delta: i32,
}

#[ui_event(Eq)]
pub struct ToggleLock;

pub struct CounterPlugin;

impl Plugin for CounterPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<CounterUiState, (IncrementCounter, ToggleLock)>::default())
            .add_systems(Startup, setup_host)
            .add_observer(on_increment)
            .add_observer(on_toggle_lock)
            .add_systems(Update, project_counter_state.after(UiIpcSet::Dispatch));
    }
}

fn setup_host(mut commands: Commands) {
    let addr: SocketAddr = "127.0.0.1:3030".parse().unwrap();
    commands.spawn((Counter, Count(0)));
    let page = commands
        .spawn(
            UiSurface::new(
                "http://127.0.0.1/",
                "Vmux Counter",
                &[
                    CounterUiState::PERMISSION,
                    IncrementCounter::PERMISSION,
                    ToggleLock::PERMISSION,
                ],
            )
            .json(),
        )
        .id();
    let bridge = UiHttpBridgeOps::new(page, "http://127.0.0.1/");
    commands.spawn((
        Name::new("Counter HTTP Bridge"),
        HttpServer::bind(addr),
        bridge,
        UiHttpOutbox::default(),
    ));
}

type UnlockedCounter = (With<Counter>, Without<Locked>);

fn on_increment(
    trigger: On<UiEvent<IncrementCounter>>,
    mut counters: Query<&mut Count, UnlockedCounter>,
) {
    for mut count in &mut counters {
        count.0 += trigger.event().delta;
    }
}

fn on_toggle_lock(
    _trigger: On<UiEvent<ToggleLock>>,
    counters: Query<(Entity, Has<Locked>), With<Counter>>,
    mut commands: Commands,
) {
    for (entity, is_locked) in &counters {
        if is_locked {
            commands.entity(entity).remove::<Locked>();
        } else {
            commands.entity(entity).insert(Locked);
        }
    }
}

fn project_counter_state(
    counters: Query<(&Count, Has<Locked>), With<Counter>>,
    pages: Query<Entity, With<UiIpcReady>>,
    mut writer: UiStateWriter<CounterUiState>,
) {
    if let Ok((count, locked)) = counters.single() {
        writer.sync_all(
            pages,
            &CounterUiState {
                count: count.0,
                locked,
            },
        );
    }
}

pub fn main() {
    App::new()
        .add_plugins((ServerPlugins, UiHttpBridgePlugin, CounterPlugin))
        .run();
}
