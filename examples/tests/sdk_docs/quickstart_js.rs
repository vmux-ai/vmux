use std::net::SocketAddr;

use vmux_sdk::prelude::*;

#[derive(Component)]
pub struct Count(pub i32);

#[ui_state(Default, Eq)]
pub struct CounterUiState {
    pub count: i32,
}

#[ui_event(Eq)]
pub struct IncrementCounter {
    pub delta: i32,
}

pub struct CounterPlugin;

impl Plugin for CounterPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<CounterUiState, IncrementCounter>::default())
            .add_systems(Startup, setup)
            .add_observer(on_increment)
            .add_systems(
                PostUpdate,
                project_counter_state
                    .in_set(FrameSet::Project)
                    .before(UiStateFlushSet),
            );
    }
}

fn setup(mut commands: Commands) {
    commands.spawn(Count(0));
}

fn on_increment(trigger: On<UiEvent<IncrementCounter>>, mut counters: Query<&mut Count>) {
    for mut count in &mut counters {
        count.0 += trigger.event().delta;
    }
}

fn project_counter_state(
    counters: Query<&Count>,
    pages: Query<Entity, With<UiIpcReady>>,
    mut writer: UiStateWriter<CounterUiState>,
) {
    if let Ok(count) = counters.single() {
        writer.sync_all(pages, &CounterUiState { count: count.0 });
    }
}

pub fn main() {
    let addr: SocketAddr = "127.0.0.1:3030".parse().unwrap();
    App::new()
        .add_plugins((
            ServerPlugins,
            WebPlugin::bind(addr).title("Vmux Counter"),
            CounterPlugin,
        ))
        .run();
}
