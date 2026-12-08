use std::collections::BTreeSet;

use bevy::prelude::{
    App, Commands, Entity, IntoScheduleConfigs, Last, Name, Plugin, Query, Update, With,
};
use vmux_api::address::{AddressOption, PageAddress};
use vmux_ecs::{UiStateEmitSet, UiStateWrite};
use vmux_session::{RunState, Session, SessionId};

use super::board::TasksBoard;
use crate::{TaskStatus, TasksUiState};

pub(super) struct SyncPlugin;

impl Plugin for SyncPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, sessions)
            .add_systems(Last, publish_state.before(UiStateEmitSet));
    }
}

fn sessions(
    sessions: Query<(&SessionId, &Name, Option<&RunState>), With<Session>>,
    mut boards: Query<&mut TasksBoard>,
) {
    for mut board in &mut boards {
        let mut changed = false;
        for task in &mut board.tasks {
            let needle = task.id.to_ascii_lowercase();
            let matched = sessions.iter().find(|(sid, name, _)| {
                (!task.session_id.is_empty() && sid.0 == task.session_id)
                    || name.as_str().to_ascii_lowercase().contains(&needle)
            });
            let Some((sid, _, run_state)) = matched else {
                continue;
            };
            if task.session_id != sid.0 {
                task.session_id.clone_from(&sid.0);
                changed = true;
            }
            let next_status = match run_state {
                Some(RunState::Streaming) => "streaming",
                Some(RunState::Errored) => "errored",
                _ => "idle",
            };
            if task.session_status != next_status {
                task.session_status = next_status.to_string();
                changed = true;
            }
            if next_status == "streaming" && task.status == TaskStatus::Backlog {
                task.status = TaskStatus::InProgress;
                changed = true;
            }
        }
        if changed {
            board.dirty = true;
        }
    }
}

fn publish_state(mut boards: Query<(Entity, &mut TasksBoard)>, mut commands: Commands) {
    for (entity, mut board) in &mut boards {
        if !board.dirty {
            continue;
        }
        board.dirty = false;
        let mut cycles = BTreeSet::new();
        for task in &board.tasks {
            if !task.cycle.trim().is_empty() {
                cycles.insert(task.cycle.clone());
            }
        }
        let state = TasksUiState {
            address: PageAddress {
                url: "vmux://tasks/".to_string(),
                current: AddressOption {
                    label: "Tasks".to_string(),
                    label_key: "tasks-title".to_string(),
                    ..Default::default()
                },
                ..Default::default()
            },
            root_path: board.root.to_string_lossy().into_owned(),
            view_mode: board.view_mode,
            active_cycle: board.active_cycle.clone(),
            cycles: cycles.into_iter().collect(),
            selected_id: board.selected_id.clone(),
            tasks: board.tasks.clone(),
            form: board.form.clone(),
            error: board.error.clone(),
        };
        commands.trigger(UiStateWrite::<TasksUiState>::from_event(entity, &state));
    }
}
