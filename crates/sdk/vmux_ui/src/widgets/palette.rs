use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

pub struct PalettePlugin;

impl Plugin for PalettePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PaletteState>()
            .add_message::<PaletteOpenRequest>()
            .add_message::<PaletteCloseRequest>()
            .add_message::<PaletteQueryRequest>()
            .add_message::<PaletteStepSelectionRequest>()
            .configure_sets(Update, PaletteSet::Apply)
            .add_systems(
                Update,
                (open, close, set_query, step_selection)
                    .chain()
                    .in_set(PaletteSet::Apply),
            );
    }
}

#[vmux_ecs::system_set]
pub enum PaletteSet {
    Apply,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PaletteStepDirection {
    #[default]
    Next,
    Previous,
}

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct PaletteState {
    pub open: bool,
    pub query: String,
    pub selected_index: usize,
    pub item_count: usize,
}

#[derive(Message, Clone, Debug, Default, PartialEq, Eq)]
pub struct PaletteOpenRequest {
    pub initial_query: Option<String>,
    pub item_count: usize,
}

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PaletteCloseRequest;

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct PaletteQueryRequest {
    pub query: String,
    pub item_count: usize,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaletteStepSelectionRequest {
    pub direction: PaletteStepDirection,
}

fn open(mut requests: MessageReader<PaletteOpenRequest>, mut state: ResMut<PaletteState>) {
    for request in requests.read() {
        state.open = true;
        if let Some(query) = &request.initial_query {
            state.query = query.clone();
        }
        state.item_count = request.item_count;
        state.selected_index = 0;
    }
}

fn close(mut requests: MessageReader<PaletteCloseRequest>, mut state: ResMut<PaletteState>) {
    if requests.read().count() == 0 {
        return;
    }
    state.open = false;
    state.query.clear();
    state.selected_index = 0;
}

fn set_query(mut requests: MessageReader<PaletteQueryRequest>, mut state: ResMut<PaletteState>) {
    for request in requests.read() {
        state.query = request.query.clone();
        state.item_count = request.item_count;
        state.selected_index = 0;
    }
}

fn step_selection(
    mut requests: MessageReader<PaletteStepSelectionRequest>,
    mut state: ResMut<PaletteState>,
) {
    for request in requests.read() {
        if !state.open || state.item_count == 0 {
            continue;
        }
        state.selected_index = match request.direction {
            PaletteStepDirection::Next => (state.selected_index + 1) % state.item_count,
            PaletteStepDirection::Previous => {
                if state.selected_index == 0 {
                    state.item_count - 1
                } else {
                    state.selected_index - 1
                }
            }
        };
    }
}
