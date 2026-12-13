use dioxus::prelude::*;
use vmux_sdk::prelude::*;

use super::counter::{CounterUiState, IncrementCounter, ToggleLock};

#[page(
    url = "app://counter/",
    title = "Counter",
    states = [CounterUiState],
    events = [IncrementCounter, ToggleLock]
)]
pub fn CounterPage() -> Element {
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
