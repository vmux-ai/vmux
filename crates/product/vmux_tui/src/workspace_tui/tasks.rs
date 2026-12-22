#![allow(non_snake_case)]

use std::path::PathBuf;

use bevy::prelude::{
    App, AppExit, Commands, Component, Entity, MessageWriter, On, Plugin, Query, Update,
};
use dioxus::prelude::*;
use vmux_ecs::{UiEvent, UiPlugin, UiStateWriter};
use vmux_job::Job;
use vmux_tui_dom::prelude::*;
use vmux_ui::hooks::{send, use_theme, use_ui_state};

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
        app.world_mut()
            .spawn((TuiPageRegistration::subtree(TASKS_PAGE_URL, Page),));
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
    TaskStore(&mut data).reload();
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
        "s" => TaskStore(&mut state.data).cycle_status(),
        "p" => TaskStore(&mut state.data).cycle_priority(),
        "r" => TaskStore(&mut state.data).reload(),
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

struct TaskStore<'a>(&'a mut TasksTuiUiState);

impl TaskStore<'_> {
    fn tasks_dir(&self) -> PathBuf {
        PathBuf::from(&self.0.workspace).join(".vmux/tasks")
    }

    fn reload(&mut self) {
        let dir = self.tasks_dir();
        let files = ListWorkspaceFiles {
            root: dir.clone(),
            ext_filter: Some("md"),
        }
        .run();
        let mut tasks = Vec::new();
        for rel in files {
            if let Ok(raw) =
                vmux_path::BoundedFile::read_regular_to_string(dir.join(&rel), 2 * 1024 * 1024)
            {
                tasks.push(TuiTaskRow::from((rel.as_str(), raw.as_str())));
            }
        }
        self.0.tasks = tasks;
        self.0.selected = self.0.selected.min(self.0.tasks.len().saturating_sub(1));
        self.0.status_message = format!("{} tasks", self.0.tasks.len());
    }

    fn cycle_status(&mut self) {
        let Some(task) = self.0.tasks.get_mut(self.0.selected) else {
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
        if !self.persist(&updated, "status", &updated.status)
            && let Some(task) = self.0.tasks.get_mut(self.0.selected)
        {
            task.status = previous;
        }
    }

    fn cycle_priority(&mut self) {
        let Some(task) = self.0.tasks.get_mut(self.0.selected) else {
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
        if !self.persist(&updated, "priority", &updated.priority)
            && let Some(task) = self.0.tasks.get_mut(self.0.selected)
        {
            task.priority = previous;
        }
    }

    fn persist(&mut self, task: &TuiTaskRow, field: &str, value: &str) -> bool {
        let path = self.tasks_dir().join(&task.filename);
        let out = vmux_path::BoundedFile::read_regular_to_string(&path, 2 * 1024 * 1024)
            .ok()
            .and_then(|raw| FrontmatterPatch(&raw).set(field, value))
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
        match vmux_path::AtomicFile::write_with_mode(&path, out.as_bytes(), 0o644) {
            Ok(()) => {
                self.0.status_message = format!("updated {} {field} -> {value}", task.id);
                true
            }
            Err(error) => {
                self.0.status_message = error.to_string();
                false
            }
        }
    }
}

struct FrontmatterPatch<'a>(&'a str);

impl FrontmatterPatch<'_> {
    fn set(self, field: &str, value: &str) -> Option<String> {
        let rest = self
            .0
            .strip_prefix("---\r\n")
            .or_else(|| self.0.strip_prefix("---\n"))?;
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
        let body = remainder?;
        let mut out = String::with_capacity(self.0.len() + 16);
        out.push_str("---\n");
        for line in lines {
            out.push_str(&line);
        }
        out.push_str(body);
        Some(out)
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
            direction: FlexDirection::Column,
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
                direction: FlexDirection::Row,
                width: Val::Percent(100.0),
                height: Val::Px(1.0),
                column_gap: 1,
                bg: BG_SURFACE,
                Badge { label: "vmux tasks".to_string(), fg: Color::Rgb(17, 17, 27), bg: FG_ACCENT, bold: true }
                Text { text: state.workspace.clone(), fg: FG_MUTED, flex_grow: 1.0 }
                Text { text: state.status_message.clone(), fg: FG_GREEN }
            }
            View {
                direction: FlexDirection::Row,
                width: Val::Percent(100.0),
                flex_grow: 1.0,
                View {
                    direction: FlexDirection::Column,
                    width: Val::Percent(55.0),
                    height: Val::Percent(100.0),
                    bg: BG_SURFACE,
                    padding: EdgeInsets::all(1),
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
                            direction: FlexDirection::Row,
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
                    direction: FlexDirection::Column,
                    flex_grow: 1.0,
                    height: Val::Percent(100.0),
                    bg: BG_PANEL,
                    padding: EdgeInsets::all(1),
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
                direction: FlexDirection::Row,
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
