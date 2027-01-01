use dioxus::prelude::{component, *};
use vmux_sdk::prelude::*;

pub static COUNTER_PAGE: Page = Page {
    url: "app://counter/",
    component: CounterPageView,
    title: "Counter",
    permissions: vmux_page::ContractBinding::<CounterUiState, CounterDelta>::PERMISSIONS,
    contract: vmux_page::ContractBinding::<CounterUiState, CounterDelta>::INSTALL,
    ..Page::DEFAULT
};

pub struct CounterPlugin;

impl Plugin for CounterPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<CounterUiState, CounterDelta>::default())
            .add_observer(attach_counter)
            .add_observer(apply_delta);
    }
}

#[component]
pub fn CounterPageView() -> Element {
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
pub struct CounterUiState {
    pub count: i32,
}

#[ui_event(Eq)]
pub struct CounterDelta {
    pub delta: i32,
}

#[derive(Component, Default)]
struct CounterValue(i32);
