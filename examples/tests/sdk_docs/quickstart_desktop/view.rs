use dioxus::prelude::*;
use vmux_sdk::prelude::*;

use super::counter::{CounterUiState, IncrementCounter};

#[page(
    url = "app://counter/",
    title = "Counter",
    states = [CounterUiState],
    events = [IncrementCounter]
)]
pub fn CounterPage() -> Element {
    let binding = use_ui_state::<CounterUiState>();
    let state = binding.state.read();
    rsx! {
        div {
            p { "Count: {state.count}" }
            button {
                onclick: move |_| {
                    let _ = send_ui_event(&IncrementCounter { delta: 1 });
                },
                "+1"
            }
        }
    }
}
