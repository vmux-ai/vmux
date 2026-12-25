use std::collections::BTreeSet;
use std::time::Duration;

use bevy_app::prelude::{App, Last, Plugin, Update};
use bevy_ecs::prelude::{Commands, Entity, Has, IntoScheduleConfigs, Name, Query, Res, With};
use bevy_ecs::schedule::common_conditions::any_with_component;
use bevy_time::Time;
use vmux_api::address::{AddressOption, PageAddress};
use vmux_ecs::session::{RunState, Session, SessionId};
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
use vmux_ecs::{UiStateEmitSet, UiStateWrite};

use super::board::TasksBoard;
use crate::platform::{Host, TasksPlatform};
use crate::{TaskStatus, TasksUiState};

struct TaskStartTimeout;

pub(super) struct SyncPlugin;

impl Plugin for SyncPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(DeadlinePlugin::<TaskStartTimeout>::default())
            .add_systems(Update, sessions.run_if(any_with_component::<TasksBoard>))
            .add_systems(
                Last,
                publish_state
                    .before(UiStateEmitSet)
                    .run_if(any_with_component::<TasksBoard>),
            );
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

const STARTING_TIMEOUT_SECS: f64 = 15.0;

fn sessions(
    sessions: Query<(&SessionId, &Name, Option<&RunState>), With<Session>>,
    mut boards: Query<(Entity, &mut TasksBoard, Has<Deadline<TaskStartTimeout>>)>,
    time: Option<Res<Time>>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let now = time.as_deref().map_or(0.0, Time::elapsed_secs_f64);
    for (board_entity, mut board, has_deadline) in &mut boards {
        let board = &mut *board;
        let root = board.root.clone();
        let mut changed = false;
        let mut earliest_start: Option<f64> = None;
        for task in &mut board.tasks {
            let needle = task.id.to_ascii_lowercase();
            let matched = sessions.iter().find(|(sid, name, _)| {
                (!task.session_id.is_empty() && sid.0 == task.session_id)
                    || TaskIdMatcher(&needle).matches(name.as_str())
            });
            let Some((sid, _, run_state)) = matched else {
                if task.session_status == "starting" {
                    let started = board.starting_since.get(&task.id).copied();
                    let timed_out =
                        started.is_none_or(|started| now - started >= STARTING_TIMEOUT_SECS);
                    if timed_out {
                        task.session_status.clear();
                        board.starting_since.remove(&task.id);
                        changed = true;
                    } else if let Some(started) = started {
                        earliest_start =
                            Some(earliest_start.map_or(started, |current| current.min(started)));
                    }
                } else if !task.session_status.is_empty() {
                    task.session_status.clear();
                    changed = true;
                }
                continue;
            };
            board.starting_since.remove(&task.id);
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
                let _ = Host::write(&root, task);
            }
        }
        if let Some(started) = earliest_start {
            if !has_deadline && let Some(clock) = clock.as_deref() {
                let remaining = (STARTING_TIMEOUT_SECS - (now - started)).clamp(0.01, 60.0);
                commands
                    .entity(board_entity)
                    .insert(Deadline::<TaskStartTimeout>::after(
                        clock,
                        Duration::from_secs_f64(remaining),
                    ));
            }
        } else if has_deadline {
            commands
                .entity(board_entity)
                .remove::<Deadline<TaskStartTimeout>>();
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
    use vmux_ecs::UiEvent;
    use vmux_test::{TestCorePlugins, TestTempDir};

    use super::*;
    use crate::{TaskItem, TaskPriority, TasksLaunchSessionRequest};

    #[test]
    fn token_boundary_matching_does_not_confuse_tsk_1_with_tsk_10() {
        assert!(TaskIdMatcher("tsk-1").matches("Work on task TSK-1 (demo)"));
        assert!(TaskIdMatcher("tsk-1").matches("TSK-1: fix bug"));
        assert!(!TaskIdMatcher("tsk-1").matches("Work on task TSK-10 (demo)"));
        assert!(!TaskIdMatcher("tsk-1").matches("XTSK-1"));
    }

    #[test]
    fn relaunch_clears_stale_session_and_starting_status_times_out() {
        let dir = TestTempDir::new("vmux-tasks-sync").unwrap();
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            bevy_time::TimePlugin,
            TestCorePlugins,
            super::super::board::BoardPlugin,
            SyncPlugin,
        ));
        let task = TaskItem {
            id: "TSK-1".into(),
            title: "Demo".into(),
            status: TaskStatus::InProgress,
            priority: TaskPriority::Medium,
            session_id: "old-session".into(),
            session_status: "idle".into(),
            ..Default::default()
        };
        Host::write(dir.path(), &task).unwrap();
        let board = app
            .world_mut()
            .spawn(TasksBoard {
                root: dir.path().to_path_buf(),
                ..Default::default()
            })
            .id();
        app.world_mut().spawn((
            Session,
            SessionId("old-session".into()),
            Name::new("Unrelated session"),
            RunState::Idle,
        ));

        app.world_mut().trigger(UiEvent {
            page: board,
            payload: TasksLaunchSessionRequest {
                task_id: "TSK-1".into(),
            },
        });
        app.update();
        {
            let state = app.world().get::<TasksBoard>(board).unwrap();
            assert!(state.tasks[0].session_id.is_empty());
            assert_eq!(state.tasks[0].session_status, "starting");
        }

        let now = app.world().resource::<Time>().elapsed_secs_f64();
        app.world_mut()
            .get_mut::<TasksBoard>(board)
            .unwrap()
            .starting_since
            .insert("TSK-1".into(), now - STARTING_TIMEOUT_SECS - 1.0);
        app.update();
        assert!(
            app.world().get::<TasksBoard>(board).unwrap().tasks[0]
                .session_status
                .is_empty()
        );

        app.world_mut().spawn((
            Session,
            SessionId("new-session".into()),
            Name::new("Work on task TSK-1 (Demo)"),
            RunState::Streaming,
        ));
        app.update();
        let state = app.world().get::<TasksBoard>(board).unwrap();
        assert_eq!(state.tasks[0].session_id, "new-session");
        assert_eq!(state.tasks[0].session_status, "streaming");
    }
}
