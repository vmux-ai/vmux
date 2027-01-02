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
    EncodedKey, TASKS_PAGE_URL, TasksTuiInitRequest, TasksTuiKeyRequest, TasksTuiUiState,
    TuiTaskRow,
};

const BG_SURFACE: Color = Color::Rgb(24, 24, 37);
const BG_PANEL: Color = Color::Rgb(30, 30, 46);
const BG_ACTIVE: Color = Color::Rgb(49, 50, 68);
const FG_PRIMARY: Color = Color::Rgb(205, 214, 244);
const FG_MUTED: Color = Color::Rgb(147, 153, 178);
const FG_ACCENT: Color = Color::Rgb(137, 180, 250);
const FG_GREEN: Color = Color::Rgb(166, 227, 161);
const FG_YELLOW: Color = Color::Rgb(249, 226, 175);

type TasksRequests = (TasksTuiInitRequest, TasksTuiKeyRequest);

pub struct TasksTuiPlugin;

impl Plugin for TasksTuiPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<TasksTuiUiState, TasksRequests>::default())
            .add_observer(on_init)
            .add_observer(on_key)
            .add_systems(Update, project_state);
        app.world_mut().spawn((
            TuiPageRegistration {
                url: TASKS_PAGE_URL,
                owns_subtree: true,
            },
            TuiPageRegistrationMount(Page as fn() -> _),
        ));
    }
}

#[derive(Component, Clone, Default)]
struct TasksPageState {
    data: TasksTuiUiState,
    dirty_ui: bool,
}

fn on_init(
    trigger: On<UiEvent<TasksTuiInitRequest>>,
    mut pages: Query<&mut TasksPageState>,
    mut commands: Commands,
) {
    let page = trigger.event().page;
    let mut data = TasksTuiUiState {
        workspace: trigger.event().payload.workspace.clone(),
        ..Default::default()
    };
    let () = TasksReloaded(&mut data).into();
    let next = TasksPageState {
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
    trigger: On<UiEvent<TasksTuiKeyRequest>>,
    mut pages: Query<&mut TasksPageState>,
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
        "j" | "Down" if state.data.selected + 1 < state.data.tasks.len() => {
            state.data.selected += 1;
        }
        "k" | "Up" => {
            state.data.selected = state.data.selected.saturating_sub(1);
        }
        "s" => {
            let () = TaskStatusCycled(&mut state.data).into();
        }
        "p" => {
            let () = TaskPriorityCycled(&mut state.data).into();
        }
        "r" => {
            let () = TasksReloaded(&mut state.data).into();
        }
        _ => {}
    }
    state.dirty_ui = true;
}

fn project_state(
    mut pages: Query<(Entity, &mut TasksPageState)>,
    mut writer: UiStateWriter<TasksTuiUiState>,
) {
    for (entity, mut state) in &mut pages {
        if !state.dirty_ui {
            continue;
        }
        state.dirty_ui = false;
        writer.push(entity, state.data.clone());
    }
}

struct TasksReloaded<'a>(&'a mut TasksTuiUiState);

impl From<TasksReloaded<'_>> for () {
    fn from(TasksReloaded(state): TasksReloaded<'_>) -> Self {
        let dir = PathBuf::from(&state.workspace).join(".vmux/tasks");
        let files = Vec::from(ListWorkspaceFiles {
            root: dir.clone(),
            ext_filter: Some("md"),
        });
        let mut tasks = Vec::new();
        for rel in files {
            if let Ok(raw) = String::try_from(vmux_path::BoundedRegular(
                (dir.join(&rel)).as_ref(),
                2 * 1024 * 1024,
            )) {
                tasks.push(TuiTaskRow::from((rel.as_str(), raw.as_str())));
            }
        }
        state.tasks = tasks;
        state.selected = state.selected.min(state.tasks.len().saturating_sub(1));
        state.status_message = format!("{} tasks", state.tasks.len());
    }
}

#[derive(Clone, Copy)]
struct TaskFieldPersisted(bool);

impl From<(&mut TasksTuiUiState, &TuiTaskRow, &str, &str)> for TaskFieldPersisted {
    fn from((state, task, field, value): (&mut TasksTuiUiState, &TuiTaskRow, &str, &str)) -> Self {
        let path = PathBuf::from(&state.workspace)
            .join(".vmux/tasks")
            .join(&task.filename);
        let out = String::try_from(vmux_path::BoundedRegular(path.as_ref(), 2 * 1024 * 1024))
            .ok()
            .and_then(|raw| PatchedFrontmatter::from((raw.as_str(), field, value)).0)
            .unwrap_or_else(|| {
                let mut fallback = format!(
                    "---\nid: {}\ntitle: {}\nstatus: {}\npriority: {}\n",
                    task.id, task.title, task.status, task.priority
                );
                if !task.branch.is_empty() {
                    fallback.push_str(&format!("branch: {}\n", task.branch));
                }
                fallback.push_str("---\n\n");
                fallback.push_str(task.body.trim());
                fallback.push('\n');
                fallback
            });
        match vmux_path::AtomicPublication::from((path.as_ref(), out.as_bytes(), 0o644)).result {
            Ok(()) => {
                state.status_message = format!("updated {} {field} -> {value}", task.id);
                Self(true)
            }
            Err(error) => {
                state.status_message = error.to_string();
                Self(false)
            }
        }
    }
}

struct TaskStatusCycled<'a>(&'a mut TasksTuiUiState);

impl From<TaskStatusCycled<'_>> for () {
    fn from(TaskStatusCycled(state): TaskStatusCycled<'_>) -> Self {
        let Some(task) = state.tasks.get_mut(state.selected) else {
            return;
        };
        let previous = task.status.clone();
        task.status = match task.status.as_str() {
            "backlog" => "in_progress",
            "in_progress" => "in_review",
            "in_review" => "done",
            _ => "backlog",
        }
        .to_string();
        let updated = task.clone();
        let saved =
            TaskFieldPersisted::from((&mut *state, &updated, "status", updated.status.as_str())).0;
        if !saved && let Some(task) = state.tasks.get_mut(state.selected) {
            task.status = previous;
        }
    }
}

struct TaskPriorityCycled<'a>(&'a mut TasksTuiUiState);

impl From<TaskPriorityCycled<'_>> for () {
    fn from(TaskPriorityCycled(state): TaskPriorityCycled<'_>) -> Self {
        let Some(task) = state.tasks.get_mut(state.selected) else {
            return;
        };
        let previous = task.priority.clone();
        task.priority = match task.priority.as_str() {
            "low" => "medium",
            "medium" => "high",
            "high" => "urgent",
            _ => "low",
        }
        .to_string();
        let updated = task.clone();
        let saved = TaskFieldPersisted::from((
            &mut *state,
            &updated,
            "priority",
            updated.priority.as_str(),
        ))
        .0;
        if !saved && let Some(task) = state.tasks.get_mut(state.selected) {
            task.priority = previous;
        }
    }
}

struct PatchedFrontmatter(Option<String>);

impl From<(&str, &str, &str)> for PatchedFrontmatter {
    fn from((raw, field, value): (&str, &str, &str)) -> Self {
        let Some(rest) = raw
            .strip_prefix("---\r\n")
            .or_else(|| raw.strip_prefix("---\n"))
        else {
            return Self(None);
        };
        let mut lines = Vec::new();
        let mut replaced = false;
        let mut remainder = None;
        let mut offset = 0;
        for line in rest.split_inclusive('\n') {
            let trimmed = line.trim_end_matches(['\r', '\n']);
            if trimmed == "---" {
                if !replaced {
                    lines.push(format!("{field}: {value}\n"));
                }
                lines.push(line.to_string());
                remainder = rest.get(offset + line.len()..);
                break;
            }
            if let Some((key, _)) = trimmed.split_once(':')
                && key.trim() == field
            {
                let ending = if line.ends_with("\r\n") { "\r\n" } else { "\n" };
                lines.push(format!("{field}: {value}{ending}"));
                replaced = true;
            } else {
                lines.push(line.to_string());
            }
            offset += line.len();
        }
        let Some(body) = remainder else {
            return Self(None);
        };
        let mut out = String::with_capacity(raw.len() + 16);
        out.push_str("---\n");
        for line in lines {
            out.push_str(&line);
        }
        out.push_str(body);
        Self(Some(out))
    }
}

impl From<(&str, &str)> for TuiTaskRow {
    fn from((filename, raw): (&str, &str)) -> Self {
        let stem = filename.trim_end_matches(".md").to_string();
        let mut row = Self {
            id: stem.clone(),
            filename: filename.to_string(),
            title: stem,
            status: "backlog".to_string(),
            priority: "medium".to_string(),
            branch: String::new(),
            body: String::new(),
        };
        let normalized = raw.replace("\r\n", "\n");
        if let Some(rest) = normalized.trim_start().strip_prefix("---\n")
            && let Some((front, body)) = rest.split_once("\n---")
        {
            for line in front.lines() {
                if let Some((k, v)) = line.split_once(':') {
                    let val = v.trim().trim_matches('"');
                    match k.trim() {
                        "id" if !val.is_empty() => row.id = val.to_string(),
                        "title" if !val.is_empty() => row.title = val.to_string(),
                        "status" if !val.is_empty() => row.status = val.to_string(),
                        "priority" if !val.is_empty() => row.priority = val.to_string(),
                        "branch" => row.branch = val.to_string(),
                        _ => {}
                    }
                }
            }
            row.body = body.trim().to_string();
        } else {
            row.body = raw.trim().to_string();
        }
        row
    }
}

#[component]
pub fn Page() -> Element {
    use_theme();
    let state = use_ui_state::<TasksTuiUiState>().state.read().clone();
    let selected_task = state.tasks.get(state.selected).cloned();

    rsx! {
        View {
            direction: Direction::Column,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            bg: BG_PANEL,
            fg: FG_PRIMARY,
            on_key: move |key: TuiKeyEvent| {
                if let Ok((encoded, ctrl)) = <(String, bool)>::try_from(EncodedKey(key)) {
                    let _ = send(&TasksTuiKeyRequest { key: encoded, ctrl });
                }
            },
            View {
                direction: Direction::Row,
                width: Val::Percent(100.0),
                height: Val::Px(1.0),
                column_gap: 1,
                bg: BG_SURFACE,
                Badge { label: "vmux tasks".to_string(), fg: Color::Rgb(17, 17, 27), bg: FG_ACCENT, bold: true }
                Text { text: state.workspace.clone(), fg: FG_MUTED, flex_grow: 1.0 }
                Text { text: state.status_message.clone(), fg: FG_GREEN }
            }
            View {
                direction: Direction::Row,
                width: Val::Percent(100.0),
                flex_grow: 1.0,
                View {
                    direction: Direction::Column,
                    width: Val::Percent(55.0),
                    height: Val::Percent(100.0),
                    bg: BG_SURFACE,
                    padding: EdgeInsets::from(1),
                    Text { text: "TASKS".to_string(), fg: FG_ACCENT, bold: true }
                    for (idx, task) in state
                        .tasks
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
                            Text { text: format!("[{}]", task.status), fg: FG_YELLOW }
                            Text { text: task.id.clone(), fg: FG_ACCENT, bold: true }
                            Text { text: task.title.clone(), fg: FG_PRIMARY, flex_grow: 1.0 }
                        }
                    }
                }
                View {
                    direction: Direction::Column,
                    flex_grow: 1.0,
                    height: Val::Percent(100.0),
                    bg: BG_PANEL,
                    padding: EdgeInsets::from(1),
                    if let Some(task) = selected_task {
                        Text { text: format!("{} · {}", task.id, task.title), fg: FG_PRIMARY, bold: true }
                        Text { text: format!("status: {}   priority: {}", task.status, task.priority), fg: FG_YELLOW }
                        if !task.branch.is_empty() {
                            Text { text: format!("branch: {}", task.branch), fg: FG_GREEN }
                        }
                        Text { text: task.body, fg: FG_MUTED }
                    } else {
                        Text { text: "No tasks in .vmux/tasks/".to_string(), fg: FG_MUTED }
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
                KeyHint { shortcut: "s".to_string(), label: "status".to_string(), key_fg: FG_GREEN, label_fg: FG_MUTED }
                KeyHint { shortcut: "p".to_string(), label: "priority".to_string(), key_fg: FG_YELLOW, label_fg: FG_MUTED }
                KeyHint { shortcut: "r".to_string(), label: "refresh".to_string(), key_fg: FG_MUTED, label_fg: FG_MUTED }
                KeyHint { shortcut: "q".to_string(), label: "quit".to_string(), key_fg: FG_MUTED, label_fg: FG_MUTED }
            }
        }
    }
}
