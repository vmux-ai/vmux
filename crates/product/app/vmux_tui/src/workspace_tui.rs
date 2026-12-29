use std::path::PathBuf;

use bevy_app::prelude::{App, Plugin};
use vmux_path::DirectoryEntries;

pub use contract::{
    CONTAINERS_PAGE_URL, ContainersTuiInitRequest, ContainersTuiUiState, EDITOR_PAGE_URL,
    EditorMode, EditorTuiInitRequest, EditorTuiUiState, FILE_PAGE_PREFIX, KNOWLEDGE_PAGE_URL,
    KnowledgeTuiInitRequest, KnowledgeTuiUiState, TASKS_PAGE_URL, TasksTuiInitRequest,
    TasksTuiUiState, WORKFLOWS_PAGE_URL, WorkflowsTuiInitRequest, WorkflowsTuiUiState,
};

pub mod containers;
mod containers_jobs;
pub mod contract;
pub mod editor;
mod editor_input;
pub mod knowledge;
pub mod tasks;
#[cfg(test)]
mod tests;
pub mod workflows;

pub struct WorkspacePagesTuiPlugin;

impl Plugin for WorkspacePagesTuiPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            editor::EditorTuiPlugin,
            knowledge::KnowledgeTuiPlugin,
            tasks::TasksTuiPlugin,
            workflows::WorkflowsTuiPlugin,
            containers::ContainersTuiPlugin,
        ));
    }
}

#[derive(Clone)]
pub(super) struct ListWorkspaceFiles {
    pub(super) root: PathBuf,
    pub(super) ext_filter: Option<&'static str>,
}

impl From<ListWorkspaceFiles> for Vec<String> {
    fn from(query: ListWorkspaceFiles) -> Self {
        let mut results = Vec::new();
        let mut stack = vec![(query.root.clone(), 0usize)];
        while let Some((dir, depth)) = stack.pop() {
            if depth > 4 || results.len() >= 200 {
                continue;
            }
            let Ok(DirectoryEntries(entries)) = DirectoryEntries::try_from(dir.as_path()) else {
                continue;
            };
            for entry in entries.flatten() {
                if results.len() >= 200 {
                    break;
                }
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') && name != ".github" && name != ".vmux" {
                    continue;
                }
                if matches!(name.as_str(), "target" | "node_modules" | ".git") {
                    continue;
                }
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                if kind.is_dir() {
                    stack.push((path, depth + 1));
                } else if kind.is_file() {
                    if let Some(ext) = query.ext_filter
                        && path.extension().and_then(|s| s.to_str()) != Some(ext)
                    {
                        continue;
                    }
                    if let Ok(rel) = path.strip_prefix(&query.root) {
                        results.push(rel.to_string_lossy().replace('\\', "/"));
                    }
                }
            }
        }
        results.sort();
        results
    }
}
