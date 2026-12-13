use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::page::{PageRoute, PageRoutePlugin};

use crate::state::HistoryUiState;

pub(super) struct StatePlugin;

impl Plugin for StatePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            vmux_ecs::UiStatePlugin::<HistoryUiState>::default(),
            PageRoutePlugin::<HistoryPageState>::default(),
        ));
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

impl PageRoute for HistoryPageState {
    fn matches(url: &str) -> bool {
        vmux_api::VmuxRoute::parse(url).is_some_and(|route| route.is_host("history"))
    }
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
