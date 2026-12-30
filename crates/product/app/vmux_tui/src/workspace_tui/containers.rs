#![allow(non_snake_case)]

use bevy_app::prelude::{App, AppExit, Plugin, Update};
use bevy_ecs::prelude::{
    Commands, Component, Entity, IntoScheduleConfigs, MessageWriter, On, Or, Query, With,
};
use dioxus::prelude::*;
use vmux_ecs::{OperationBundle, UiEvent, UiPlugin, UiStateWriter};
use vmux_job::{BlockingTaskFailed, JobSet};
use vmux_ui::hooks::{send, use_theme, use_ui_state};
use vmux_ui::tui::prelude::*;

use super::containers_jobs::{
    ContainersJobsPlugin, DockerListOutcome, DockerLogsOutcome, PendingDockerList,
    PendingDockerLogs,
};
use super::contract::{
    CONTAINERS_PAGE_URL, ContainersTuiInitRequest, ContainersTuiKeyRequest, ContainersTuiUiState,
    EncodedKey, TuiContainerRow,
};

const BG_SURFACE: Color = Color::Rgb(24, 24, 37);
const BG_PANEL: Color = Color::Rgb(30, 30, 46);
const BG_ACTIVE: Color = Color::Rgb(49, 50, 68);
const FG_PRIMARY: Color = Color::Rgb(205, 214, 244);
const FG_MUTED: Color = Color::Rgb(147, 153, 178);
const FG_ACCENT: Color = Color::Rgb(137, 180, 250);
const FG_GREEN: Color = Color::Rgb(166, 227, 161);

type ContainersRequests = (ContainersTuiInitRequest, ContainersTuiKeyRequest);

pub struct ContainersTuiPlugin;

impl Plugin for ContainersTuiPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            UiPlugin::<ContainersTuiUiState, ContainersRequests>::default(),
            ContainersJobsPlugin,
        ))
        .add_observer(on_init)
        .add_observer(on_key)
        .add_systems(
            Update,
            (apply_docker_list, apply_docker_logs).in_set(JobSet::Apply),
        )
        .add_systems(Update, project_state.after(JobSet::Apply));
        app.world_mut().spawn((
            TuiPageRegistration {
                url: CONTAINERS_PAGE_URL,
                owns_subtree: true,
            },
            TuiPageRegistrationMount(Page as fn() -> _),
        ));
    }
}

#[derive(Component, Clone, Default)]
struct ContainersPageState {
    data: ContainersTuiUiState,
    list_request_id: u64,
    logs_request_id: u64,
    dirty_ui: bool,
}

#[derive(Component, Clone, Copy)]
struct DockerTaskTarget {
    page: Entity,
    request_id: u64,
}

fn on_init(
    trigger: On<UiEvent<ContainersTuiInitRequest>>,
    mut pages: Query<&mut ContainersPageState>,
    mut commands: Commands,
) {
    let page = trigger.event().page;
    let (list_request_id, logs_request_id) = pages.get(page).map_or((1, 1), |existing| {
        (
            existing.list_request_id.wrapping_add(1),
            existing.logs_request_id.wrapping_add(1),
        )
    });
    let next = ContainersPageState {
        data: ContainersTuiUiState::default(),
        list_request_id,
        logs_request_id,
        dirty_ui: true,
    };
    if let Ok(mut existing) = pages.get_mut(page) {
        *existing = next;
    } else {
        commands.entity(page).insert(next);
    }
    commands.spawn((
        OperationBundle::named("tui.containers.list"),
        DockerTaskTarget {
            page,
            request_id: list_request_id,
        },
        PendingDockerList,
    ));
}

fn on_key(
    trigger: On<UiEvent<ContainersTuiKeyRequest>>,
    mut pages: Query<&mut ContainersPageState>,
    mut exit: MessageWriter<AppExit>,
    mut commands: Commands,
) {
    let page = trigger.event().page;
    let Ok(mut state) = pages.get_mut(page) else {
        return;
    };
    let req = &trigger.event().payload;
    if req.ctrl {
        if req.key == "c" {
            exit.write(AppExit::Success);
        }
        return;
    }
    if req.key == "q" {
        exit.write(AppExit::Success);
        return;
    }
    match req.key.as_str() {
        "j" | "Down" if state.data.selected + 1 < state.data.containers.len() => {
            state.data.selected += 1;
            state.data.logs.clear();
            state.logs_request_id = state.logs_request_id.wrapping_add(1);
            if let Some(container_id) = state
                .data
                .containers
                .get(state.data.selected)
                .map(|row| row.id.clone())
            {
                commands.spawn((
                    OperationBundle::named("tui.containers.logs"),
                    DockerTaskTarget {
                        page,
                        request_id: state.logs_request_id,
                    },
                    PendingDockerLogs { container_id },
                ));
            }
        }
        "k" | "Up" => {
            let previous = state.data.selected;
            state.data.selected = state.data.selected.saturating_sub(1);
            if state.data.selected != previous {
                state.data.logs.clear();
            }
            state.logs_request_id = state.logs_request_id.wrapping_add(1);
            if let Some(container_id) = state
                .data
                .containers
                .get(state.data.selected)
                .map(|row| row.id.clone())
            {
                commands.spawn((
                    OperationBundle::named("tui.containers.logs"),
                    DockerTaskTarget {
                        page,
                        request_id: state.logs_request_id,
                    },
                    PendingDockerLogs { container_id },
                ));
            } else {
                state.data.logs.clear();
            }
        }
        "r" => {
            state.list_request_id = state.list_request_id.wrapping_add(1);
            commands.spawn((
                OperationBundle::named("tui.containers.list"),
                DockerTaskTarget {
                    page,
                    request_id: state.list_request_id,
                },
                PendingDockerList,
            ));
        }
        _ => {}
    }
    state.dirty_ui = true;
}

fn apply_docker_list(
    tasks: Query<
        (
            Entity,
            &DockerTaskTarget,
            Option<&DockerListOutcome>,
            Option<&BlockingTaskFailed<DockerListOutcome>>,
        ),
        Or<(
            With<DockerListOutcome>,
            With<BlockingTaskFailed<DockerListOutcome>>,
        )>,
    >,
    mut pages: Query<&mut ContainersPageState>,
    mut commands: Commands,
) {
    for (entity, target, outcome, failed) in &tasks {
        commands.entity(entity).try_despawn();
        let Ok(mut state) = pages.get_mut(target.page) else {
            continue;
        };
        if state.list_request_id != target.request_id {
            continue;
        }
        match (outcome, failed) {
            (Some(DockerListOutcome(Ok(rows))), _) => {
                let previous_id = state
                    .data
                    .containers
                    .get(state.data.selected)
                    .map(|row| row.id.clone());
                state.data.containers = rows
                    .iter()
                    .map(|(id, name, image, status)| TuiContainerRow {
                        id: id.clone(),
                        name: name.clone(),
                        image: image.clone(),
                        status: status.clone(),
                    })
                    .collect();
                state.data.selected = state
                    .data
                    .selected
                    .min(state.data.containers.len().saturating_sub(1));
                state.data.status_message = format!("{} containers", state.data.containers.len());
                state.logs_request_id = state.logs_request_id.wrapping_add(1);
                let next_id = state
                    .data
                    .containers
                    .get(state.data.selected)
                    .map(|row| row.id.clone());
                if next_id != previous_id {
                    state.data.logs.clear();
                }
                if let Some(container_id) = next_id {
                    commands.spawn((
                        OperationBundle::named("tui.containers.logs"),
                        DockerTaskTarget {
                            page: target.page,
                            request_id: state.logs_request_id,
                        },
                        PendingDockerLogs { container_id },
                    ));
                } else {
                    state.data.logs.clear();
                }
                state.dirty_ui = true;
            }
            (Some(DockerListOutcome(Err(error))), _) => {
                state.data.containers.clear();
                state.data.logs.clear();
                state.logs_request_id = state.logs_request_id.wrapping_add(1);
                state.data.status_message = error.clone();
                state.dirty_ui = true;
            }
            (None, Some(failed)) => {
                state.data.containers.clear();
                state.data.logs.clear();
                state.logs_request_id = state.logs_request_id.wrapping_add(1);
                state.data.status_message = failed.error.to_string();
                state.dirty_ui = true;
            }
            (None, None) => {}
        }
    }
}

fn apply_docker_logs(
    tasks: Query<
        (
            Entity,
            &DockerTaskTarget,
            Option<&DockerLogsOutcome>,
            Option<&BlockingTaskFailed<DockerLogsOutcome>>,
        ),
        Or<(
            With<DockerLogsOutcome>,
            With<BlockingTaskFailed<DockerLogsOutcome>>,
        )>,
    >,
    mut pages: Query<&mut ContainersPageState>,
    mut commands: Commands,
) {
    for (entity, target, outcome, failed) in &tasks {
        commands.entity(entity).try_despawn();
        let Ok(mut state) = pages.get_mut(target.page) else {
            continue;
        };
        if state.logs_request_id != target.request_id {
            continue;
        }
        state.data.logs = match (outcome, failed) {
            (Some(DockerLogsOutcome(text)), _) => text.lines().map(str::to_owned).collect(),
            (None, Some(failed)) => vec![format!("failed to read logs: {}", failed.error)],
            (None, None) => continue,
        };
        state.dirty_ui = true;
    }
}

fn project_state(
    mut pages: Query<(Entity, &mut ContainersPageState)>,
    mut writer: UiStateWriter<ContainersTuiUiState>,
) {
    for (entity, mut state) in &mut pages {
        if !state.dirty_ui {
            continue;
        }
        state.dirty_ui = false;
        writer.push(entity, state.data.clone());
    }
}

#[component]
pub fn Page() -> Element {
    use_theme();
    let state = use_ui_state::<ContainersTuiUiState>().state.read().clone();

    rsx! {
        View {
            direction: Direction::Column,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            bg: BG_PANEL,
            fg: FG_PRIMARY,
            on_key: move |key: TuiKeyEvent| {
                if let Ok((encoded, ctrl)) = <(String, bool)>::try_from(EncodedKey(key)) {
                    let _ = send(&ContainersTuiKeyRequest { key: encoded, ctrl });
                }
            },
            View {
                direction: Direction::Row,
                width: Val::Percent(100.0),
                height: Val::Px(1.0),
                column_gap: 1,
                bg: BG_SURFACE,
                Badge { label: "vmux containers".to_string(), fg: Color::Rgb(17, 17, 27), bg: FG_ACCENT, bold: true }
                Text { text: state.status_message.clone(), fg: FG_MUTED, flex_grow: 1.0 }
            }
            View {
                direction: Direction::Row,
                width: Val::Percent(100.0),
                flex_grow: 1.0,
                View {
                    direction: Direction::Column,
                    width: Val::Percent(45.0),
                    height: Val::Percent(100.0),
                    bg: BG_SURFACE,
                    padding: EdgeInsets::from(1),
                    Text { text: "CONTAINERS".to_string(), fg: FG_ACCENT, bold: true }
                    for (idx, row) in state
                        .containers
                        .iter()
                        .enumerate()
                        .skip(state.selected.saturating_sub(23))
                        .take(24)
                    {
                        View {
                            key: "{idx}",
                            direction: Direction::Row,
                            width: Val::Percent(100.0),
                            height: Val::Px(1.0),
                            column_gap: 1,
                            bg: if idx == state.selected { BG_ACTIVE } else { BG_SURFACE },
                            Text { text: row.name.clone(), fg: FG_PRIMARY, bold: true }
                            Text { text: row.status.clone(), fg: FG_GREEN, flex_grow: 1.0 }
                        }
                    }
                }
                View {
                    direction: Direction::Column,
                    flex_grow: 1.0,
                    height: Val::Percent(100.0),
                    bg: BG_PANEL,
                    padding: EdgeInsets::from(1),
                    Text { text: "LOGS".to_string(), fg: FG_ACCENT, bold: true }
                    for (idx, line) in state.logs.iter().enumerate().take(25) {
                        Text { key: "{idx}", text: line.clone(), fg: FG_MUTED }
                    }
                }
            }
            View {
                direction: Direction::Row,
                width: Val::Percent(100.0),
                height: Val::Px(1.0),
                column_gap: 2,
                bg: BG_SURFACE,
                KeyHint { shortcut: "j/k".to_string(), label: "select".to_string(), key_fg: FG_ACCENT, label_fg: FG_MUTED }
                KeyHint { shortcut: "r".to_string(), label: "refresh".to_string(), key_fg: FG_MUTED, label_fg: FG_MUTED }
                KeyHint { shortcut: "q".to_string(), label: "quit".to_string(), key_fg: FG_MUTED, label_fg: FG_MUTED }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use vmux_ecs::time::TimePlugin;

    use super::*;

    fn test_app() -> App {
        let mut app = App::new();
        app.add_plugins((
            TimePlugin,
            vmux_ecs::OperationPlugin,
            vmux_job::JobsPlugin,
            vmux_ecs::UiIpcPlugin,
            ContainersTuiPlugin,
        ));
        app
    }

    fn row(id: &str) -> TuiContainerRow {
        TuiContainerRow {
            id: id.to_string(),
            name: id.to_string(),
            image: "alpine".to_string(),
            status: "Up".to_string(),
        }
    }

    #[test]
    fn selection_change_clears_previous_logs_before_publishing() {
        let mut app = test_app();
        let page = app
            .world_mut()
            .spawn(ContainersPageState {
                data: ContainersTuiUiState {
                    containers: vec![row("c1"), row("c2")],
                    selected: 0,
                    logs: vec!["c1-log".to_string()],
                    status_message: "2 containers".to_string(),
                },
                list_request_id: 1,
                logs_request_id: 1,
                dirty_ui: false,
            })
            .id();

        app.world_mut().trigger(UiEvent {
            page,
            payload: ContainersTuiKeyRequest {
                key: "j".to_string(),
                ctrl: false,
            },
        });
        let state = app.world().get::<ContainersPageState>(page).unwrap();
        assert_eq!(state.data.selected, 1);
        assert!(state.data.logs.is_empty());
        assert_eq!(state.logs_request_id, 2);

        app.world_mut()
            .get_mut::<ContainersPageState>(page)
            .unwrap()
            .data
            .logs = vec!["c2-log".to_string()];
        app.world_mut().trigger(UiEvent {
            page,
            payload: ContainersTuiKeyRequest {
                key: "k".to_string(),
                ctrl: false,
            },
        });
        let state = app.world().get::<ContainersPageState>(page).unwrap();
        assert_eq!(state.data.selected, 0);
        assert!(state.data.logs.is_empty());
        assert_eq!(state.logs_request_id, 3);

        let mut app = test_app();
        let page = app
            .world_mut()
            .spawn(ContainersPageState {
                data: ContainersTuiUiState {
                    containers: vec![row("c1")],
                    selected: 0,
                    logs: vec!["c1-log".to_string()],
                    status_message: "1 containers".to_string(),
                },
                list_request_id: 1,
                logs_request_id: 3,
                dirty_ui: false,
            })
            .id();
        app.world_mut().spawn((
            DockerTaskTarget {
                page,
                request_id: 1,
            },
            DockerListOutcome(Ok(vec![(
                "c2".to_string(),
                "c2".to_string(),
                "alpine".to_string(),
                "Up".to_string(),
            )])),
        ));
        app.update();
        let state = app.world().get::<ContainersPageState>(page).unwrap();
        assert_eq!(state.data.containers.len(), 1);
        assert_eq!(state.data.containers[0].id, "c2");
        assert!(state.data.logs.is_empty());
        assert_eq!(state.logs_request_id, 4);
    }

    #[test]
    fn empty_list_and_list_error_reject_stale_inflight_logs() {
        let mut app = test_app();
        let page = app
            .world_mut()
            .spawn(ContainersPageState {
                data: ContainersTuiUiState {
                    containers: vec![row("c1")],
                    selected: 0,
                    logs: vec!["old-log".to_string()],
                    status_message: "1 containers".to_string(),
                },
                list_request_id: 2,
                logs_request_id: 5,
                dirty_ui: false,
            })
            .id();

        app.world_mut().spawn((
            DockerTaskTarget {
                page,
                request_id: 2,
            },
            DockerListOutcome(Ok(Vec::new())),
        ));
        app.update();
        app.world_mut().spawn((
            DockerTaskTarget {
                page,
                request_id: 5,
            },
            DockerLogsOutcome("stale-after-empty".to_string()),
        ));
        app.update();
        let state = app.world().get::<ContainersPageState>(page).unwrap();
        assert!(state.data.containers.is_empty());
        assert!(state.data.logs.is_empty());
        assert_eq!(state.logs_request_id, 6);

        let error_logs_request_id = state.logs_request_id;
        app.world_mut().spawn((
            DockerTaskTarget {
                page,
                request_id: 2,
            },
            DockerListOutcome(Err("daemon down".to_string())),
        ));
        app.update();
        app.world_mut().spawn((
            DockerTaskTarget {
                page,
                request_id: error_logs_request_id,
            },
            DockerLogsOutcome("stale-after-error".to_string()),
        ));
        app.update();
        let state = app.world().get::<ContainersPageState>(page).unwrap();
        assert!(state.data.containers.is_empty());
        assert!(state.data.logs.is_empty());
        assert_eq!(state.data.status_message, "daemon down");
        assert_eq!(state.logs_request_id, error_logs_request_id + 1);
    }
}
