use std::time::Duration;

use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_app::ecs::ExpiresAt;
use vmux_app::ecs::time::{
    Clock, Deadline, DeadlinePlugin, DeadlineReached, Debounce, DebounceMut,
};
use vmux_app::prelude::*;

// Solves deterministic timer testing and scheduling using a controllable fake Clock
// driving Deadline, Debounce, and ExpiresAt auto-despawn.
fn main() {
    let clock = Clock::fake(START_MS);
    let mut config = WindowHostConfig::new("ECS Primitive: Deadlines & Clock")
        .size(760, 540)
        .page(&DEADLINE_PAGE)
        .stylesheet(vmux_examples::STYLESHEET);
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config = config.headless();
    }
    App::new()
        .insert_resource(clock)
        .add_plugins((
            DefaultPlugins.set(WindowHostPlugin::new(config)),
            DeadlinePlugin::<Refresh>::default(),
            DeadlinePlugin::<Autosave>::default(),
            DeadlineExamplePlugin,
        ))
        .run();
}

const START_MS: i64 = 1_700_000_000_000;

static DEADLINE_PAGE: Page = Page::pane("app://primitive-deadline/", DeadlineView)
    .titled("Deadlines & Clock")
    .with_permissions(&[
        DeadlineUiState::PERMISSION,
        AdvanceClockEvent::PERMISSION,
        ResetDebounceEvent::PERMISSION,
        RespawnTimerEvent::PERMISSION,
    ]);

struct DeadlineExamplePlugin;

impl Plugin for DeadlineExamplePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<
            DeadlineUiState,
            (AdvanceClockEvent, ResetDebounceEvent, RespawnTimerEvent),
        >::default())
            .init_resource::<TimerLedger>()
            .add_systems(Startup, seed_timers)
            .add_observer(on_advance_clock)
            .add_observer(on_reset_debounce)
            .add_observer(on_respawn_timer)
            .add_observer(on_refresh_reached)
            .add_observer(on_autosave_reached)
            .add_systems(Update, publish_state);
    }
}

#[component]
fn DeadlineView() -> Element {
    let binding = use_ui_state::<DeadlineUiState>();
    let state = binding.state.read().clone();
    rsx! {
        div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans p-6 space-y-5",
            div { class: "space-y-1",
                h1 { class: "text-xl font-semibold tracking-tight", "Clock::fake, DeadlinePlugin, Debounce & ExpiresAt" }
                p { class: "text-xs text-zinc-400",
                    "Step virtual time forward deterministically to fire Refresh (2s), Autosave debounce (3s), and ExpiresAt entity despawn (10s)."
                }
            }
            div { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-4 grid grid-cols-4 gap-3",
                div {
                    div { class: "text-xs text-zinc-400", "Fake Clock" }
                    div { class: "text-base font-mono text-blue-300 mt-1", "+{state.elapsed_secs}s" }
                }
                div {
                    div { class: "text-xs text-zinc-400", "Entity State" }
                    div {
                        class: if state.alive {
                            "text-sm font-medium text-emerald-300 mt-1"
                        } else {
                            "text-sm font-medium text-red-300 mt-1"
                        },
                        if state.alive { "Alive" } else { "Expired & Despawned" }
                    }
                }
                div {
                    div { class: "text-xs text-zinc-400", "Refresh (2s)" }
                    div { class: "text-sm font-mono text-zinc-200 mt-1", "{state.refresh_status}" }
                }
                div {
                    div { class: "text-xs text-zinc-400", "Autosave (3s)" }
                    div { class: "text-sm font-mono text-zinc-200 mt-1", "{state.autosave_status}" }
                }
            }
            div { class: "flex flex-wrap gap-2",
                for step in [1_u64, 2, 5] {
                    button {
                        class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-3.5 py-2 text-xs font-medium text-white cursor-pointer",
                        onclick: move |_| {
                            let _ = send_ui_event(&AdvanceClockEvent { secs: step });
                        },
                        "Advance +{step}s"
                    }
                }
                button {
                    class: "rounded-lg bg-amber-600 hover:bg-amber-500 px-3.5 py-2 text-xs font-medium text-white cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&ResetDebounceEvent {});
                    },
                    "Reset Autosave Debounce (+3s)"
                }
                button {
                    class: "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-3.5 py-2 text-xs font-medium text-zinc-200 cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&RespawnTimerEvent {});
                    },
                    "Respawn Timer Entity"
                }
            }
            div { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-4 space-y-2",
                h2 { class: "text-xs font-semibold uppercase tracking-wider text-zinc-400", "DeadlineReached Event Log" }
                if state.events.is_empty() {
                    p { class: "text-xs text-zinc-500", "Advance the fake clock to trigger deadlines." }
                } else {
                    ul { class: "space-y-1.5 text-xs font-mono text-emerald-300",
                        for line in state.events {
                            li { class: "rounded bg-zinc-950 px-2.5 py-1.5", "{line}" }
                        }
                    }
                }
            }
        }
    }
}

fn spawn_timer_entity(commands: &mut Commands, clock: &Clock, ledger: &mut TimerLedger) {
    let mut debounce = Debounce::<Autosave>::new(Duration::from_secs(3));
    DebounceMut(&mut debounce).reset(clock);
    commands.spawn((
        TrackedTimer,
        Deadline::<Refresh>::after(clock, Duration::from_secs(2)),
        debounce,
        ExpiresAt::after(clock, Duration::from_secs(10)),
    ));
    ledger.refresh_fired = false;
    ledger.autosave_fired = false;
}

fn seed_timers(clock: Res<Clock>, mut ledger: ResMut<TimerLedger>, mut commands: Commands) {
    spawn_timer_entity(&mut commands, &clock, &mut ledger);
}

fn on_advance_clock(trigger: On<UiEvent<AdvanceClockEvent>>, clock: Res<Clock>) {
    vmux_app::ecs::time::ClockOps(&clock).advance(Duration::from_secs(trigger.event().secs));
}

fn on_reset_debounce(
    _trigger: On<UiEvent<ResetDebounceEvent>>,
    clock: Res<Clock>,
    mut timers: Query<&mut Debounce<Autosave>, With<TrackedTimer>>,
    mut ledger: ResMut<TimerLedger>,
) {
    if let Ok(mut debounce) = timers.single_mut() {
        DebounceMut(&mut debounce).reset(&clock);
        ledger.autosave_fired = false;
        let elapsed =
            (vmux_app::ecs::time::ClockOps(&clock).unix_millis() - START_MS).max(0) / 1000;
        ledger
            .events
            .push(format!("+{elapsed}s  Debounce<Autosave> reset (+3s)"));
    }
}

fn on_respawn_timer(
    _trigger: On<UiEvent<RespawnTimerEvent>>,
    clock: Res<Clock>,
    existing: Query<Entity, With<TrackedTimer>>,
    mut ledger: ResMut<TimerLedger>,
    mut commands: Commands,
) {
    for entity in &existing {
        commands.entity(entity).despawn();
    }
    spawn_timer_entity(&mut commands, &clock, &mut ledger);
    let elapsed = (vmux_app::ecs::time::ClockOps(&clock).unix_millis() - START_MS).max(0) / 1000;
    ledger.events.push(format!(
        "+{elapsed}s  Respawned entity (Refresh 2s, Debounce 3s, ExpiresAt 10s)"
    ));
}

fn on_refresh_reached(
    _reached: On<DeadlineReached<Refresh>>,
    clock: Res<Clock>,
    mut ledger: ResMut<TimerLedger>,
) {
    ledger.refresh_fired = true;
    let elapsed = (vmux_app::ecs::time::ClockOps(&clock).unix_millis() - START_MS).max(0) / 1000;
    ledger
        .events
        .push(format!("+{elapsed}s  DeadlineReached<Refresh> fired"));
}

fn on_autosave_reached(
    _reached: On<DeadlineReached<Autosave>>,
    clock: Res<Clock>,
    mut ledger: ResMut<TimerLedger>,
) {
    ledger.autosave_fired = true;
    let elapsed = (vmux_app::ecs::time::ClockOps(&clock).unix_millis() - START_MS).max(0) / 1000;
    ledger
        .events
        .push(format!("+{elapsed}s  DeadlineReached<Autosave> fired"));
}

fn publish_state(
    clock: Res<Clock>,
    timers: Query<(), With<TrackedTimer>>,
    ledger: Res<TimerLedger>,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    mut writer: UiStateWriter<DeadlineUiState>,
) {
    let alive = !timers.is_empty();
    let elapsed_secs =
        ((vmux_app::ecs::time::ClockOps(&clock).unix_millis() - START_MS).max(0) / 1000) as u64;
    let refresh_status = if ledger.refresh_fired {
        "Fired".into()
    } else if alive {
        "Armed".into()
    } else {
        "Despawned".into()
    };
    let autosave_status = if ledger.autosave_fired {
        "Fired".into()
    } else if alive {
        "Debouncing".into()
    } else {
        "Despawned".into()
    };
    writer.sync_all(
        pages,
        &DeadlineUiState {
            elapsed_secs,
            alive,
            refresh_status,
            autosave_status,
            events: ledger.events.clone(),
        },
    );
}

struct Refresh;
struct Autosave;

#[derive(Component)]
struct TrackedTimer;

#[derive(Resource, Default)]
struct TimerLedger {
    refresh_fired: bool,
    autosave_fired: bool,
    events: Vec<String>,
}

#[ui_state(Default, Eq)]
struct DeadlineUiState {
    elapsed_secs: u64,
    alive: bool,
    refresh_status: String,
    autosave_status: String,
    events: Vec<String>,
}

#[ui_event(Eq)]
struct AdvanceClockEvent {
    secs: u64,
}

#[ui_event(Eq)]
struct ResetDebounceEvent {}

#[ui_event(Eq)]
struct RespawnTimerEvent {}
