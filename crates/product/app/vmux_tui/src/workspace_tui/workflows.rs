#![allow(non_snake_case)]

use std::path::PathBuf;

use bevy_app::prelude::{App, AppExit, Plugin, Update};
use bevy_ecs::prelude::{Commands, Component, Entity, MessageWriter, On, Query};
use dioxus::prelude::*;
use vmux_ecs::{UiEvent, UiPlugin, UiStateWriter};
use vmux_ui::hooks::{send, use_theme, use_ui_state};
use vmux_ui::tui::prelude::*;

use super::ListWorkspaceFiles;

use super::contract::{
    EncodedKey, TuiWorkflowRow, WORKFLOWS_PAGE_URL, WorkflowsTuiInitRequest,
    WorkflowsTuiKeyRequest, WorkflowsTuiUiState,
};

const BG_SURFACE: Color = Color::Rgb(24, 24, 37);
const BG_PANEL: Color = Color::Rgb(30, 30, 46);
const BG_ACTIVE: Color = Color::Rgb(49, 50, 68);
const FG_PRIMARY: Color = Color::Rgb(205, 214, 244);
const FG_MUTED: Color = Color::Rgb(147, 153, 178);
const FG_ACCENT: Color = Color::Rgb(137, 180, 250);

type WorkflowsRequests = (WorkflowsTuiInitRequest, WorkflowsTuiKeyRequest);

pub struct WorkflowsTuiPlugin;

impl Plugin for WorkflowsTuiPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<WorkflowsTuiUiState, WorkflowsRequests>::default())
            .add_observer(on_init)
            .add_observer(on_key)
            .add_systems(Update, project_state);
        app.world_mut().spawn((
            TuiPageRegistration {
                url: WORKFLOWS_PAGE_URL,
                owns_subtree: true,
            },
            TuiPageRegistrationMount(Page as fn() -> _),
        ));
    }
}

#[derive(Component, Clone, Default)]
struct WorkflowsPageState {
    data: WorkflowsTuiUiState,
    dirty_ui: bool,
}

fn on_init(
    trigger: On<UiEvent<WorkflowsTuiInitRequest>>,
    mut pages: Query<&mut WorkflowsPageState>,
    mut commands: Commands,
) {
    let page = trigger.event().page;
    let mut data = WorkflowsTuiUiState {
        workspace: trigger.event().payload.workspace.clone(),
        ..Default::default()
    };
    let () = WorkflowsReloaded(&mut data).into();
    let next = WorkflowsPageState {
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
    trigger: On<UiEvent<WorkflowsTuiKeyRequest>>,
    mut pages: Query<&mut WorkflowsPageState>,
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
        "j" | "Down" if state.data.selected + 1 < state.data.workflows.len() => {
            state.data.selected += 1;
        }
        "k" | "Up" => {
            state.data.selected = state.data.selected.saturating_sub(1);
        }
        "r" => {
            let () = WorkflowsReloaded(&mut state.data).into();
        }
        _ => {}
    }
    state.dirty_ui = true;
}

fn project_state(
    mut pages: Query<(Entity, &mut WorkflowsPageState)>,
    mut writer: UiStateWriter<WorkflowsTuiUiState>,
) {
    for (entity, mut state) in &mut pages {
        if !state.dirty_ui {
            continue;
        }
        state.dirty_ui = false;
        writer.push(entity, state.data.clone());
    }
}

struct WorkflowsReloaded<'a>(&'a mut WorkflowsTuiUiState);

impl From<WorkflowsReloaded<'_>> for () {
    fn from(WorkflowsReloaded(state): WorkflowsReloaded<'_>) -> Self {
        let dir = PathBuf::from(&state.workspace).join(".github/workflows");
        let files = Vec::from(ListWorkspaceFiles {
            root: dir.clone(),
            ext_filter: Some("yml"),
        });
        let mut rows = Vec::new();
        for rel in files {
            let full = dir.join(&rel);
            let body = String::try_from(vmux_path::BoundedRegular(full.as_ref(), 2 * 1024 * 1024))
                .unwrap_or_default();
            let name = body
                .lines()
                .find_map(|line| line.strip_prefix("name:"))
                .map(|v| v.trim().trim_matches('"').to_string())
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| rel.trim_end_matches(".yml").to_string());
            let jobs_count = body
                .lines()
                .filter(|line| {
                    line.starts_with("  ") && !line.starts_with("    ") && line.ends_with(':')
                })
                .count();
            rows.push(TuiWorkflowRow {
                name,
                path: format!(".github/workflows/{rel}"),
                summary: format!("{jobs_count} jobs"),
                body,
            });
        }
        state.workflows = rows;
        state.selected = state.selected.min(state.workflows.len().saturating_sub(1));
        state.status_message = format!("{} workflows", state.workflows.len());
    }
}

#[component]
pub fn Page() -> Element {
    use_theme();
    let state = use_ui_state::<WorkflowsTuiUiState>().state.read().clone();
    let selected = state.workflows.get(state.selected).cloned();

    rsx! {
        View {
            direction: Direction::Column,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            bg: BG_PANEL,
            fg: FG_PRIMARY,
            on_key: move |key: TuiKeyEvent| {
                if let Ok((encoded, ctrl)) = <(String, bool)>::try_from(EncodedKey(key)) {
                    let _ = send(&WorkflowsTuiKeyRequest { key: encoded, ctrl });
                }
            },
            View {
                direction: Direction::Row,
                width: Val::Percent(100.0),
                height: Val::Px(1.0),
                column_gap: 1,
                bg: BG_SURFACE,
                Badge { label: "vmux workflows".to_string(), fg: Color::Rgb(17, 17, 27), bg: FG_ACCENT, bold: true }
                Text { text: state.workspace.clone(), fg: FG_MUTED, flex_grow: 1.0 }
                Text { text: state.status_message.clone(), fg: FG_MUTED }
            }
            View {
                direction: Direction::Row,
                width: Val::Percent(100.0),
                flex_grow: 1.0,
                View {
                    direction: Direction::Column,
                    width: Val::Px(32.0),
                    height: Val::Percent(100.0),
                    bg: BG_SURFACE,
                    padding: EdgeInsets::from(1),
                    Text { text: "WORKFLOWS".to_string(), fg: FG_ACCENT, bold: true }
                    for (idx, wf) in state
                        .workflows
                        .iter()
                        .enumerate()
                        .skip(state.selected.saturating_sub(25))
                        .take(26)
                    {
                        View {
                            key: "{idx}",
                            direction: Direction::Row,
                            width: Val::Percent(100.0),
                            height: Val::Px(1.0),
                            column_gap: 1,
                            bg: if idx == state.selected { BG_ACTIVE } else { BG_SURFACE },
                            Text { text: wf.name.clone(), fg: FG_PRIMARY, flex_grow: 1.0 }
                            Text { text: wf.summary.clone(), fg: FG_MUTED }
                        }
                    }
                }
                View {
                    direction: Direction::Column,
                    flex_grow: 1.0,
                    height: Val::Percent(100.0),
                    bg: BG_PANEL,
                    padding: EdgeInsets::from(1),
                    if let Some(wf) = selected {
                        Text { text: format!("{} ({})", wf.name, wf.path), fg: FG_ACCENT, bold: true }
                        for (idx, line) in wf.body.lines().enumerate().take(25) {
                            Text { key: "{idx}", text: line.to_string(), fg: FG_PRIMARY }
                        }
                    } else {
                        Text { text: "No workflows discovered in .github/workflows/".to_string(), fg: FG_MUTED }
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
