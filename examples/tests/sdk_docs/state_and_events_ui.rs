use dioxus::prelude::*;
use vmux_sdk::prelude::*;

#[contract(Default, Eq)]
pub struct TodoRow {
    pub title: String,
    pub done: bool,
}

#[ui_state(Default, Eq)]
pub struct TodoUiState {
    pub items: Vec<TodoRow>,
    pub focus_version: u64,
}

#[ui_event(Eq)]
pub struct AddTodo {
    pub title: String,
}

#[page(url = "app://todo/", title = "Todo", states = [TodoUiState], events = [AddTodo])]
pub fn TodoPageView() -> Element {
    let binding = use_ui_state::<TodoUiState>();
    let state = binding.state.read();
    rsx! {
        ul {
            for row in &state.items {
                li { "{row.title}" }
            }
        }
        button {
            onclick: move |_| {
                let _ = send_ui_event(&AddTodo { title: "Ship v1".into() });
            },
            "Add task"
        }
    }
}
