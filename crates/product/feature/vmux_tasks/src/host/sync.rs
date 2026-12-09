use std::collections::BTreeSet;

use bevy::prelude::{
    App, Commands, Entity, IntoScheduleConfigs, Last, Name, Plugin, Query, Update, With,
};
use vmux_api::address::{AddressOption, PageAddress};
use vmux_ecs::{UiStateEmitSet, UiStateWrite};
use vmux_session::{RunState, Session, SessionId};

use super::board::TasksBoard;
use crate::driver::TasksIo;
use crate::{TaskStatus, TasksUiState};

pub(super) struct SyncPlugin;

impl Plugin for SyncPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, sessions)
            .add_systems(Last, publish_state.before(UiStateEmitSet));
    }
}

struct TaskIdMatcher<'a>(&'a str);

impl TaskIdMatcher<'_> {
    fn matches(&self, name: &str) -> bool {
        if self.0.is_empty() {
            return false;
        }
        let lower = name.to_ascii_lowercase();
        let bytes = lower.as_bytes();
        let mut offset = 0;
        while let Some(pos) = lower.get(offset..).and_then(|s| s.find(self.0)) {
            let start = offset + pos;
            let end = start + self.0.len();
            let before_ok = start == 0 || !bytes[start - 1].is_ascii_alphanumeric();
            let after_ok = end == bytes.len() || !bytes[end].is_ascii_alphanumeric();
            if before_ok && after_ok {
                return true;
            }
            offset = start
                + lower
                    .get(start..)
                    .and_then(|s| s.chars().next())
                    .map_or(1, char::len_utf8);
        }
        false
    }
}

fn sessions(
    sessions: Query<(&SessionId, &Name, Option<&RunState>), With<Session>>,
    mut boards: Query<&mut TasksBoard>,
) {
    for mut board in &mut boards {
        let root = board.root.clone();
        let mut changed = false;
        for task in &mut board.tasks {
            let needle = task.id.to_ascii_lowercase();
            let matched = sessions.iter().find(|(sid, name, _)| {
                (!task.session_id.is_empty() && sid.0 == task.session_id)
                    || TaskIdMatcher(&needle).matches(name.as_str())
            });
            let Some((sid, _, run_state)) = matched else {
                if !task.session_status.is_empty() && task.session_status != "starting" {
                    task.session_status.clear();
                    changed = true;
                }
                continue;
            };
            let mut persist = false;
            if task.session_id != sid.0 {
                task.session_id.clone_from(&sid.0);
                changed = true;
                persist = true;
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
                persist = true;
            }
            if persist {
                let _ = TasksIo::write(&root, task);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_boundary_matching_does_not_confuse_tsk_1_with_tsk_10() {
        assert!(TaskIdMatcher("tsk-1").matches("Work on task TSK-1 (demo)"));
        assert!(TaskIdMatcher("tsk-1").matches("TSK-1: fix bug"));
        assert!(!TaskIdMatcher("tsk-1").matches("Work on task TSK-10 (demo)"));
        assert!(!TaskIdMatcher("tsk-1").matches("XTSK-1"));
    }
}
