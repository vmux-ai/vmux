use bevy::prelude::*;
use bevy_cef::prelude::UiInput;
use vmux_ecs::page::PageReady;

use crate::state::HistoryUiState;

pub(super) struct StatePlugin;

impl Plugin for StatePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(vmux_ecs::UiStatePlugin::<HistoryUiState>::default())
            .add_observer(page_ready);
    }
}

#[derive(Component, Clone, Debug)]
#[require(vmux_ecs::UiState<HistoryUiState>)]
pub(super) struct HistoryPageState {
    pub(super) query: Option<String>,
    pub(super) limit: u32,
    pub(super) has_more: bool,
    pub(super) clear_confirm_open: bool,
}

impl Default for HistoryPageState {
    fn default() -> Self {
        Self {
            query: None,
            limit: 50,
            has_more: false,
            clear_confirm_open: false,
        }
    }
}

pub(super) fn search(state: &mut HistoryPageState, query: &str) {
    let query = query.trim();
    state.query = if query.is_empty() {
        None
    } else {
        Some(query.to_string())
    };
    state.limit = 50;
    state.has_more = false;
}

pub(super) fn load_more(state: &mut HistoryPageState) {
    if !state.has_more {
        return;
    }
    state.has_more = false;
    state.limit = state.limit.saturating_add(50);
}

fn page_ready(
    trigger: On<UiInput<PageReady>>,
    pages: Query<&vmux_ecs::PageMetadata>,
    mut commands: Commands,
) {
    let entity = trigger.event().webview;
    let Ok(page) = pages.get(entity) else {
        return;
    };
    if !vmux_api::VmuxRoute::parse(&page.url).is_some_and(|route| route.is_host("history")) {
        return;
    }
    commands.entity(entity).insert(HistoryPageState::default());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_resets_pagination_and_duplicate_load_more_is_ignored() {
        let mut state = HistoryPageState {
            has_more: true,
            ..Default::default()
        };
        load_more(&mut state);
        load_more(&mut state);
        assert_eq!(state.limit, 100);

        search(&mut state, " git ");
        assert_eq!(state.query.as_deref(), Some("git"));
        assert_eq!(state.limit, 50);

        search(&mut state, "  ");
        assert_eq!(state.query, None);
    }
}
