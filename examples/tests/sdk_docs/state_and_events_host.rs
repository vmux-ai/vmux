use dioxus::prelude::*;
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

pub struct CounterUiPlugin;

impl Plugin for CounterUiPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<CounterUiState, (IncrementCounter, ToggleLock)>::default())
            .add_systems(Startup, seed_counter)
            .add_observer(on_increment)
            .add_observer(on_toggle_lock)
            .add_systems(
                PostUpdate,
                project_counter_state
                    .in_set(FrameSet::Project)
                    .before(UiStateFlushSet),
            );
    }
}

fn seed_counter(mut commands: Commands) {
    commands.spawn((Counter, Count(0)));
}

fn on_increment(
    trigger: On<UiEvent<IncrementCounter>>,
    mut counters: Query<&mut Count, (With<Counter>, Without<Locked>)>,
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

#[page(
    url = "app://counter/",
    title = "Counter",
    states = [CounterUiState],
    events = [IncrementCounter, ToggleLock]
)]
pub fn CounterPageView() -> Element {
    let binding = use_ui_state::<CounterUiState>();
    let state = binding.state.read();
    rsx! {
        div {
            p { "Count: {state.count}" }
            button {
                disabled: state.locked,
                onclick: move |_| {
                    let _ = send_ui_event(&IncrementCounter { delta: 1 });
                },
                "+1"
            }
            button {
                onclick: move |_| {
                    let _ = send_ui_event(&ToggleLock);
                },
                if state.locked { "Unlock" } else { "Lock" }
            }
        }
    }
}
