pub use vmux_api::command_bar::{
    HistoryEntry, HistorySuggestionsRequest, HistorySuggestionsResponse,
};

#[vmux_api::ui_event]
pub struct HistoryQueryRequest {
    pub query: String,
}

#[vmux_api::ui_event]
pub struct HistoryLoadMoreRequest;

#[vmux_api::ui_event]
pub struct HistoryDeleteRequest {
    pub url_entity_bits: u64,
}

#[vmux_api::ui_event]
pub struct HistoryClearAllRequest;

#[vmux_api::ui_event(Eq)]
pub struct HistoryClearConfirmRequest {
    pub open: bool,
}

#[vmux_api::ui_event]
pub struct HistoryOpenRequest {
    pub url: String,
    pub in_new_stack: bool,
}

#[vmux_api::ui_event]
pub struct HistorySelectRequest {
    pub url_entity_bits: Option<u64>,
}
