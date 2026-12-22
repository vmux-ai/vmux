#![allow(non_snake_case)]

use std::process::Command;
use std::time::Duration;

use bevy::prelude::{
    App, AppExit, Commands, Component, Entity, MessageWriter, On, Plugin, Query, Update,
};
use dioxus::prelude::*;
use vmux_ecs::{UiEvent, UiPlugin, UiStateWriter};
use vmux_job::Job;
use vmux_tui_dom::prelude::*;
use vmux_ui::hooks::{send, use_theme, use_ui_state};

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
        app.add_plugins(UiPlugin::<ContainersTuiUiState, ContainersRequests>::default())
            .add_observer(on_init)
            .add_observer(on_key)
            .add_systems(Update, project_state);
        app.world_mut()
            .spawn((TuiPageRegistration::subtree(CONTAINERS_PAGE_URL, Page),));
    }
}

#[derive(Component, Clone, Default)]
struct ContainersPageState {
    data: ContainersTuiUiState,
    dirty_ui: bool,
}

fn on_init(
    trigger: On<UiEvent<ContainersTuiInitRequest>>,
    mut pages: Query<&mut ContainersPageState>,
    mut commands: Commands,
) {
    let page = trigger.event().page;
    let mut data = ContainersTuiUiState::default();
    ContainerPoller(&mut data).refresh();
    let next = ContainersPageState {
        data,
        dirty_ui: true,
    };
    if let Ok(mut existing) = pages.get_mut(page) {
        *existing = next;
    } else {
        commands.entity(page).insert(next);
    }
}

fn on_key(
    trigger: On<UiEvent<ContainersTuiKeyRequest>>,
    mut pages: Query<&mut ContainersPageState>,
    mut exit: MessageWriter<AppExit>,
) {
    let Ok(mut state) = pages.get_mut(trigger.event().page) else {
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
            ContainerPoller(&mut state.data).load_logs();
        }
        "k" | "Up" => {
            state.data.selected = state.data.selected.saturating_sub(1);
            ContainerPoller(&mut state.data).load_logs();
        }
        "r" => ContainerPoller(&mut state.data).refresh(),
        _ => {}
    }
    state.dirty_ui = true;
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

struct ContainerPoller<'a>(&'a mut ContainersTuiUiState);

impl ContainerPoller<'_> {
    fn refresh(&mut self) {
        match ListDockerContainers.run() {
            Ok(rows) => {
                self.0.containers = rows
                    .into_iter()
                    .map(|(id, name, image, status)| TuiContainerRow {
                        id,
                        name,
                        image,
                        status,
                    })
                    .collect();
                self.0.selected = self
                    .0
                    .selected
                    .min(self.0.containers.len().saturating_sub(1));
                self.0.status_message = format!("{} containers", self.0.containers.len());
                self.load_logs();
            }
            Err(error) => {
                self.0.containers.clear();
                self.0.logs.clear();
                self.0.status_message = error;
            }
        }
    }

    fn load_logs(&mut self) {
        let Some(row) = self.0.containers.get(self.0.selected) else {
            self.0.logs.clear();
            return;
        };
        self.0.logs = DockerContainerLogs(row.id.clone())
            .run()
            .lines()
            .map(str::to_owned)
            .collect();
    }
}

#[derive(Clone)]
struct ListDockerContainers;

impl Job for ListDockerContainers {
    type Output = Result<Vec<(String, String, String, String)>, String>;

    fn run(self) -> Self::Output {
        let mut command = Command::new("docker");
        command.args([
            "ps",
            "-a",
            "--format",
            "{{.ID}}\t{{.Names}}\t{{.Image}}\t{{.Status}}",
        ]);
        let output = vmux_job::process::BoundedProcess::run_output(
            command,
            Duration::from_secs(5),
            512 * 1024,
        )
        .map_err(|error| format!("docker unavailable: {error}"))?;
        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(if err.is_empty() {
                "docker daemon not running".to_string()
            } else {
                err
            });
        }
        let mut rows = Vec::new();
        for line in String::from_utf8_lossy(&output.stdout).lines() {
            let parts: Vec<&str> = line.split('\t').collect();
            if parts.len() >= 4 {
                rows.push((
                    parts[0].to_string(),
                    parts[1].to_string(),
                    parts[2].to_string(),
                    parts[3].to_string(),
                ));
            }
        }
        Ok(rows)
    }
}

#[derive(Clone)]
struct DockerContainerLogs(String);

impl Job for DockerContainerLogs {
    type Output = String;

    fn run(self) -> Self::Output {
        let mut command = Command::new("docker");
        command.args(["logs", "--tail", "80", &self.0]);
        match vmux_job::process::BoundedProcess::run_output(
            command,
            Duration::from_secs(5),
            512 * 1024,
        ) {
            Ok(out) => {
                let mut combined = String::from_utf8_lossy(&out.stdout).into_owned();
                let stderr = String::from_utf8_lossy(&out.stderr);
                if !stderr.trim().is_empty() {
                    if !combined.is_empty() {
                        combined.push('\n');
                    }
                    combined.push_str(&stderr);
                }
                combined
            }
            Err(error) => format!("failed to read logs: {error}"),
        }
    }
}

#[component]
pub fn Page() -> Element {
    use_theme();
    let state = use_ui_state::<ContainersTuiUiState>().state.read().clone();

    rsx! {
        View {
            direction: FlexDirection::Column,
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
                direction: FlexDirection::Row,
                width: Val::Percent(100.0),
                height: Val::Px(1.0),
                column_gap: 1,
                bg: BG_SURFACE,
                Badge { label: "vmux containers".to_string(), fg: Color::Rgb(17, 17, 27), bg: FG_ACCENT, bold: true }
                Text { text: state.status_message.clone(), fg: FG_MUTED, flex_grow: 1.0 }
            }
            View {
                direction: FlexDirection::Row,
                width: Val::Percent(100.0),
                flex_grow: 1.0,
                View {
                    direction: FlexDirection::Column,
                    width: Val::Percent(45.0),
                    height: Val::Percent(100.0),
                    bg: BG_SURFACE,
                    padding: EdgeInsets::all(1),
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
                            direction: FlexDirection::Row,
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
                    direction: FlexDirection::Column,
                    flex_grow: 1.0,
                    height: Val::Percent(100.0),
                    bg: BG_PANEL,
                    padding: EdgeInsets::all(1),
                    Text { text: "LOGS".to_string(), fg: FG_ACCENT, bold: true }
                    for (idx, line) in state.logs.iter().enumerate().take(25) {
                        Text { key: "{idx}", text: line.clone(), fg: FG_MUTED }
                    }
                }
            }
            View {
                direction: FlexDirection::Row,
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
