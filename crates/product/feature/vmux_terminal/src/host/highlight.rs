use bevy::prelude::*;
use bevy_cef::prelude::{UiEventPlugin, UiInput};
use vmux_ecs::{UiState, UiStatePlugin, UiStateWrite};

use crate::event::{TerminalHighlightRequest, TerminalHighlightUiState};

pub(super) struct HighlightPlugin;

impl Plugin for HighlightPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiStatePlugin::<TerminalHighlightUiState>::default())
            .add_plugins(UiEventPlugin::<(TerminalHighlightRequest,)>::default())
            .add_observer(on_request)
            .add_systems(Update, project_ui);
    }
}

#[derive(Component, Clone, Default)]
struct HighlightState {
    open: bool,
    query: String,
}

fn on_request(
    trigger: On<UiInput<TerminalHighlightRequest>>,
    mut states: Query<&mut HighlightState>,
    mut commands: Commands,
) {
    let page = trigger.event().webview;
    let payload = &trigger.event().payload;
    let query = if payload.open {
        payload.query.clone()
    } else {
        String::new()
    };
    if let Ok(mut state) = states.get_mut(page) {
        state.open = payload.open;
        state.query = query;
    } else {
        commands.entity(page).insert(HighlightState {
            open: payload.open,
            query,
        });
    }
}

#[allow(clippy::type_complexity)]
fn project_ui(
    pages: Query<
        (
            Entity,
            &HighlightState,
            Option<&UiState<TerminalHighlightUiState>>,
        ),
        Changed<HighlightState>,
    >,
    mut commands: Commands,
) {
    for (entity, state, current) in &pages {
        let snapshot = TerminalHighlightUiState {
            open: state.open,
            query: state.query.clone(),
        };
        if current
            .is_some_and(|existing| vmux_ecs::UiStateOps(existing).current() == Some(&snapshot))
        {
            continue;
        }
        commands.trigger(UiStateWrite::<TerminalHighlightUiState>::from_event(
            entity, &snapshot,
        ));
    }
}
