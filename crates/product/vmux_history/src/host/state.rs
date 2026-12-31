use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::page::PageRoutePlugin;
use vmux_query::{InfinitePages, InfiniteQuerySubscription, Phase};

use crate::event::HistoryEntry;
use crate::state::HistoryUiState;

pub(super) const HISTORY_PAGE_SIZE: u32 = 50;

pub(super) struct HistoryFeed;

pub(super) struct StatePlugin;

impl Plugin for StatePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            vmux_ecs::UiStatePlugin::<HistoryUiState>::default(),
            PageRoutePlugin::<HistoryPageState>::new(|url| {
                vmux_api::VmuxRoute::try_from(url)
                    .ok()
                    .is_some_and(|route| route.as_ref().host_str() == Some("history"))
            }),
        ));
    }
}

#[derive(Component, Clone, Debug)]
#[require(
    vmux_ecs::UiState<HistoryUiState>,
    InfiniteQuerySubscription<HistoryFeed, Option<String>>,
    InfinitePages<HistoryFeed, Vec<HistoryEntry>, usize>,
    Phase
)]
pub(super) struct HistoryPageState {
    pub(super) query: Option<String>,
    pub(super) limit: u32,
    pub(super) has_more: bool,
    pub(super) loading_more: bool,
    pub(super) selected_url_bits: Option<u64>,
    pub(super) clear_confirm_open: bool,
}

impl Default for HistoryPageState {
    fn default() -> Self {
        Self {
            query: None,
            limit: HISTORY_PAGE_SIZE,
            has_more: false,
            loading_more: false,
            selected_url_bits: None,
            clear_confirm_open: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{HistoryLoadMoreRequest, HistoryQueryRequest};
    use crate::host::query::HistoryQueryPlugin;
    use vmux_ecs::UiEvent;

    #[test]
    fn search_resets_pagination_and_duplicate_load_more_is_ignored() {
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            StatePlugin,
            HistoryQueryPlugin,
        ));
        let page = app
            .world_mut()
            .spawn(HistoryPageState {
                has_more: true,
                ..Default::default()
            })
            .id();

        app.world_mut().trigger(UiEvent {
            page,
            payload: HistoryLoadMoreRequest,
        });
        app.world_mut().trigger(UiEvent {
            page,
            payload: HistoryLoadMoreRequest,
        });
        app.world_mut().flush();
        assert_eq!(
            app.world().get::<HistoryPageState>(page).unwrap().limit,
            100
        );

        app.world_mut().trigger(UiEvent {
            page,
            payload: HistoryQueryRequest {
                query: " git ".into(),
            },
        });
        app.world_mut().flush();
        let state = app.world().get::<HistoryPageState>(page).unwrap();
        assert_eq!(state.query.as_deref(), Some("git"));
        assert_eq!(state.limit, 50);

        app.world_mut().trigger(UiEvent {
            page,
            payload: HistoryQueryRequest { query: "  ".into() },
        });
        app.world_mut().flush();
        assert_eq!(
            app.world().get::<HistoryPageState>(page).unwrap().query,
            None
        );
    }
}
