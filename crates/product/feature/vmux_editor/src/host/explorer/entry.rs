use std::path::PathBuf;
use vmux_ecs::UiIpcEventPlugin;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::Task;
use vmux_ecs::OperationPlugin;
use vmux_ecs::event::{
    ExplorerCreateDirectoryPromptRequest, ExplorerCreateFilePromptRequest,
    ExplorerDeletePromptRequest, ExplorerPromptDismissRequest, ExplorerPromptDraftRequest,
    ExplorerPromptSubmitRequest, ExplorerRenamePromptRequest,
};
use vmux_knowledge::{KnowledgeRenamePlugin, RawSnapshot};

mod dialog;
mod operations;
mod rename;
#[cfg(test)]
mod tests;

pub(super) struct ExplorerEntryPlugin;

impl Plugin for ExplorerEntryPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<OperationPlugin>() {
            app.add_plugins(OperationPlugin);
        }
        if !app.is_plugin_added::<KnowledgeRenamePlugin>() {
            app.add_plugins(KnowledgeRenamePlugin);
        }
        app.init_resource::<RenameSequence>();
        app.add_plugins((
            UiIpcEventPlugin::<(
                ExplorerCreateFilePromptRequest,
                ExplorerCreateDirectoryPromptRequest,
                ExplorerRenamePromptRequest,
                ExplorerDeletePromptRequest,
                ExplorerPromptDraftRequest,
                ExplorerPromptSubmitRequest,
                ExplorerPromptDismissRequest,
            )>::default(),
            dialog::DialogPlugin,
            operations::OperationsPlugin,
            rename::RenamePlugin,
        ));
    }
}

#[derive(Component)]
struct CreateFilePrompt;

#[derive(Component)]
struct CreateDirectoryPrompt;

#[derive(Component)]
struct RenamePrompt;

#[derive(Component)]
struct DeletePrompt;

#[derive(Component)]
struct PromptTarget {
    path: PathBuf,
    name: String,
}

#[derive(Component, Default)]
struct PromptDraft(String);

#[derive(Component)]
struct PromptDirty;

#[derive(EntityEvent)]
struct CreateEntry {
    #[event_target]
    entity: Entity,
    parent: PathBuf,
    name: String,
    is_dir: bool,
}

#[derive(EntityEvent)]
struct RenameEntry {
    #[event_target]
    entity: Entity,
    path: PathBuf,
    name: String,
}

#[derive(EntityEvent)]
struct DeleteEntry {
    #[event_target]
    entity: Entity,
    path: PathBuf,
}

struct ExplorerCreateOutcome {
    path: PathBuf,
    parent: PathBuf,
    is_dir: bool,
}

#[derive(Component, Clone)]
struct ExplorerRenameOutcome {
    old_path: PathBuf,
    new_path: PathBuf,
    parent: PathBuf,
    was_dir: bool,
}

struct ExplorerDeleteOutcome {
    path: PathBuf,
    parent: PathBuf,
    was_dir: bool,
}

#[derive(Component)]
struct ExplorerCreateTask(Task<std::result::Result<ExplorerCreateOutcome, String>>);

#[derive(Component)]
struct ExplorerRenameTask(Task<std::result::Result<ExplorerRenameOutcome, String>>);

#[derive(Component)]
struct ExplorerDeleteTask(Task<std::result::Result<ExplorerDeleteOutcome, String>>);

#[derive(Component)]
struct RenamePending {
    root: PathBuf,
    old: PathBuf,
    parent: PathBuf,
    name: String,
}

#[derive(Component)]
struct KnowledgeSourceTask(Task<std::result::Result<RawSnapshot, String>>);

#[derive(EntityEvent)]
struct BeginRename {
    entity: Entity,
}

#[derive(EntityEvent)]
struct RenameFinished {
    entity: Entity,
    moved: Option<ExplorerRenameOutcome>,
    result: std::result::Result<(), String>,
}

#[derive(Resource, Default)]
struct RenameSequence(u32);

#[derive(Component)]
struct RenameRootTask(Task<RenameRootFacts>);

#[derive(Component)]
struct RenameRootFacts {
    project: Option<PathBuf>,
    vault: Option<PathBuf>,
}

#[derive(Component)]
struct VaultRenameRoot(PathBuf);

#[derive(Component)]
struct VaultRenameActive;

#[derive(Component)]
struct CapturePending;
