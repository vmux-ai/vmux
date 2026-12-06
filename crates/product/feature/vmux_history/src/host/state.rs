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
    use crate::event::{HistoryLoadMoreRequest, HistoryQueryRequest};
    use crate::host::query::HistoryQueryPlugin;

    #[test]
    fn search_resets_pagination_and_duplicate_load_more_is_ignored() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, StatePlugin, HistoryQueryPlugin));
        let page = app
            .world_mut()
            .spawn(HistoryPageState {
                has_more: true,
                ..Default::default()
            })
            .id();

        app.world_mut().trigger(UiInput {
            webview: page,
            payload: HistoryLoadMoreRequest,
        });
        app.world_mut().trigger(UiInput {
            webview: page,
            payload: HistoryLoadMoreRequest,
        });
        app.world_mut().flush();
        assert_eq!(
            app.world().get::<HistoryPageState>(page).unwrap().limit,
            100
        );

        app.world_mut().trigger(UiInput {
            webview: page,
            payload: HistoryQueryRequest {
                query: " git ".into(),
            },
        });
        app.world_mut().flush();
        let state = app.world().get::<HistoryPageState>(page).unwrap();
        assert_eq!(state.query.as_deref(), Some("git"));
        assert_eq!(state.limit, 50);

        app.world_mut().trigger(UiInput {
            webview: page,
            payload: HistoryQueryRequest { query: "  ".into() },
        });
        app.world_mut().flush();
        assert_eq!(
            app.world().get::<HistoryPageState>(page).unwrap().query,
            None
        );
    }
}
