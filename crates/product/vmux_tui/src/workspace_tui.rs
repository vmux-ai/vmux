use bevy::prelude::{App, Plugin};

pub use contract::{
    CONTAINERS_PAGE_URL, ContainersTuiInitRequest, ContainersTuiUiState, EDITOR_PAGE_URL,
    EditorMode, EditorTuiInitRequest, EditorTuiUiState, FILE_PAGE_PREFIX, KNOWLEDGE_PAGE_URL,
    KnowledgeTuiInitRequest, KnowledgeTuiUiState, TASKS_PAGE_URL, TasksTuiInitRequest,
    TasksTuiUiState, WORKFLOWS_PAGE_URL, WORKSPACE_PAGE_PERMISSIONS, WorkflowsTuiInitRequest,
    WorkflowsTuiUiState,
};

pub mod containers;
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
