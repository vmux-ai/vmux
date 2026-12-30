pub use vmux_contract::event::*;

#[vmux_api::ui_state(Default, Eq)]
pub struct TerminalHighlightUiState {
    pub open: bool,
    pub query: String,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct TerminalHighlightRequest {
    pub open: bool,
    pub query: String,
}
