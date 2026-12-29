use crate::event::HistoryEntry;

#[vmux_api::ui_state(Default)]
pub struct HistoryUiState {
    pub entries: Vec<HistoryEntry>,
    pub total_count: u32,
    pub has_more: bool,
    pub loading_more: bool,
    pub query: String,
    pub selected_url_bits: Option<u64>,
    pub clear_confirm_open: bool,
}

#[cfg(test)]
mod tests {
    use rkyv::rancor;

    use super::*;

    #[test]
    fn history_snapshot_round_trips_through_ui_state() {
        let state = HistoryUiState {
            entries: vec![HistoryEntry {
                url_entity_bits: 7,
                url: "https://example.com".to_string(),
                title: "Example".to_string(),
                favicon_url: String::new(),
                visit_created_at: 1,
                visit_count: 2,
                last_visited_at: 3,
            }],
            total_count: 42,
            has_more: true,
            loading_more: true,
            query: "example".to_string(),
            selected_url_bits: Some(7),
            clear_confirm_open: true,
        };
        let bytes = rkyv::to_bytes::<rancor::Error>(&state).unwrap();
        let decoded = rkyv::from_bytes::<HistoryUiState, rancor::Error>(&bytes).unwrap();

        assert_eq!(decoded.entries.len(), 1);
        assert_eq!(decoded.entries[0].url_entity_bits, 7);
        assert_eq!(decoded.total_count, 42);
        assert!(decoded.has_more);
        assert!(decoded.loading_more);
        assert_eq!(decoded.query, "example");
        assert_eq!(decoded.selected_url_bits, Some(7));
        assert!(decoded.clear_confirm_open);
    }
}
