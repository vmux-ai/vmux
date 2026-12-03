use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_app::prelude::*;

fn main() {
    // Configure the native window with the compiled Tailwind stylesheet.
    let mut config = WindowHostConfig::new("Vmux Counter")
        .size(480, 320)
        .page(&COUNTER_PAGE)
        .stylesheet(vmux_examples::STYLESHEET);
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config = config.headless();
    }
    App::new()
        .add_plugins((
            DefaultPlugins.set(WindowHostPlugin::new(config)),
            CounterPlugin,
        ))
        .run();
}

static COUNTER_PAGE: Page = Page::pane("app://counter/", CounterPageView)
    .titled("Counter")
    .with_permissions(&[CounterUiState::PERMISSION, CounterDelta::PERMISSION]);

// Registers UI state/event channels and counter observers.
struct CounterPlugin;

impl Plugin for CounterPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<CounterUiState, CounterDelta>::default())
            .add_observer(attach_counter)
            .add_observer(apply_delta);
    }
}

#[component]
fn CounterPageView() -> Element {
    let binding = use_ui_state::<CounterUiState>();
    let count = binding.state.read().count;
    rsx! {
        div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans flex items-center justify-center p-6",
            div { class: "text-center space-y-5",
                h1 { class: "text-2xl font-semibold tracking-tight", "Vmux Counter" }
                div { class: "flex items-center justify-center gap-4",
                    button {
                        class: "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-5 py-2 text-lg font-medium text-white cursor-pointer",
                        onclick: move |_| { let _ = send_ui_event(&CounterDelta { delta: -1 }); },
                        "-"
                    }
                    span { class: "min-w-12 text-3xl font-semibold tabular-nums", "{count}" }
                    button {
                        class: "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-5 py-2 text-lg font-medium text-white cursor-pointer",
                        onclick: move |_| { let _ = send_ui_event(&CounterDelta { delta: 1 }); },
                        "+"
                    }
                }
            }
        }
    }
}

// Initializes per-page counter state once UI IPC is ready.
fn attach_counter(
    trigger: On<Add<UiIpcReady>>,
    pages: Query<(), With<HostedPage>>,
    mut writer: UiStateWriter<CounterUiState>,
    mut commands: Commands,
) {
    let page = trigger.event_target();
    if !pages.contains(page) {
        return;
    }
    commands.entity(page).try_insert(CounterValue(0));
    writer.push(page, CounterUiState { count: 0 });
}

// Applies +/- events from the UI and pushes the updated snapshot.
fn apply_delta(
    trigger: On<UiEvent<CounterDelta>>,
    mut counters: Query<&mut CounterValue>,
    mut writer: UiStateWriter<CounterUiState>,
) {
    let page = trigger.event().page;
    let Ok(mut value) = counters.get_mut(page) else {
        return;
    };
    value.0 += trigger.event().delta;
    writer.push(page, CounterUiState { count: value.0 });
}

#[ui_state(Default, Eq)]
struct CounterUiState {
    count: i32,
}

#[ui_event(Eq)]
struct CounterDelta {
    delta: i32,
}

#[derive(Component, Default)]
struct CounterValue(i32);
