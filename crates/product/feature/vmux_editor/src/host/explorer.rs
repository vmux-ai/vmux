use std::path::{Path, PathBuf};

use bevy_app::prelude::*;
use bevy_ecs::message::Messages;
use bevy_ecs::prelude::*;
use vmux_contract::event::{
    ExplorerCloseEditor, ExplorerDocument, ExplorerFileDeleted, ExplorerFileRenamed,
    ExplorerGotoLineRequest, ExplorerNavigateRequest, ExplorerPanelConfig, ExplorerPanelWidthSaved,
};
use vmux_ecs::UiIpcEventPlugin;
use vmux_feature::settings::SettingsSaveRequest;

use crate::EditorSettings;
use crate::host::editor::{FileNavigateRequest, FileView};
use crate::host::navigation::PendingGoto;
use outline::OutlinePlugin;
pub(crate) use outline::OutlineRows;
pub(crate) use tabs::{ArchivedEditorState, RestoreEditors};

mod outline;
mod tabs;

pub(super) struct ExplorerPlugin;

impl Plugin for ExplorerPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            OutlinePlugin,
            TabsPlugin,
            UiIpcEventPlugin::<(ExplorerCloseEditor,)>::default(),
        ))
        .add_systems(
            Update,
            (sync_document, clear_removed_document, sync_settings),
        )
        .add_observer(save_width)
        .add_observer(on_navigate)
        .add_observer(on_goto_line)
        .add_observer(on_file_deleted)
        .add_observer(on_file_renamed);
    }
}

pub(super) struct TabsPlugin;

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct OutlineDirty;

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct OpenEditorsDirty;

#[derive(Component, Default)]
pub(super) struct ExplorerState {
    pub(crate) open_editors: Vec<PathBuf>,
    active_editor: Option<PathBuf>,
    active_editor_is_dir: bool,
}

pub(super) struct OpenEditorNoted;

impl From<(&mut ExplorerState, &Path)> for OpenEditorNoted {
    fn from((state, path): (&mut ExplorerState, &Path)) -> Self {
        if !state.open_editors.iter().any(|open| open == path) {
            state.open_editors.push(path.to_path_buf());
        }
        Self
    }
}

fn sync_document(
    views: Populated<(Entity, &FileView), Or<(Added<FileView>, Changed<FileView>)>>,
    mut commands: Commands,
) {
    for (entity, view) in &views {
        commands.entity(entity).insert(ExplorerDocument {
            path: view.path.clone(),
        });
    }
}

fn clear_removed_document(mut removed: RemovedComponents<FileView>, mut commands: Commands) {
    for entity in removed.read() {
        if let Ok(mut entity_commands) = commands.get_entity(entity) {
            entity_commands.remove::<ExplorerDocument>();
        }
    }
}

fn sync_settings(
    settings: Populated<&EditorSettings>,
    mut current: Query<&mut ExplorerPanelConfig>,
    mut commands: Commands,
) {
    let Some(settings) = settings.iter().next() else {
        return;
    };
    let next = ExplorerPanelConfig {
        default_visible: settings.explorer.visible(),
        width: settings.explorer.width(),
    };
    match current.iter_mut().next() {
        Some(mut existing) => {
            if *existing != next {
                *existing = next;
            }
        }
        None => {
            commands.spawn((Name::new("Explorer panel config"), next));
        }
    }
}

fn save_width(
    trigger: On<ExplorerPanelWidthSaved>,
    mut settings: Query<&mut EditorSettings>,
    saves: Option<ResMut<Messages<SettingsSaveRequest>>>,
) {
    if let Some(mut settings) = settings.iter_mut().next() {
        settings.explorer.width = Some(trigger.event().width);
        if let Some(mut saves) = saves {
            saves.write(SettingsSaveRequest);
        }
    }
}

fn on_navigate(trigger: On<ExplorerNavigateRequest>, mut commands: Commands) {
    let event = trigger.event();
    commands.trigger(FileNavigateRequest::new(
        event.entity,
        event.path.clone(),
        event.top_line,
    ));
    if let Some((line, col, end_col)) = event.selection {
        commands
            .entity(event.entity)
            .insert(PendingGoto::selection(line, col, end_col));
    }
}

fn on_goto_line(
    trigger: On<ExplorerGotoLineRequest>,
    mut writer: MessageWriter<crate::lsp::manager::LspGoto>,
) {
    let event = trigger.event();
    writer.write(crate::lsp::manager::LspGoto {
        entity: event.entity,
        path: event.path.clone(),
        line: event.line,
        utf16_col: 0,
        origin: None,
    });
}

fn on_file_deleted(
    trigger: On<ExplorerFileDeleted>,
    mut states: Query<&mut ExplorerState>,
    mut commands: Commands,
) {
    let event = trigger.event();
    if let Ok(mut state) = states.get_mut(event.entity) {
        state
            .open_editors
            .retain(|open| !open.starts_with(&event.path));
    }
    commands.entity(event.entity).insert(OpenEditorsDirty);
    commands.queue(crate::host::parked_edits::EvictDeletedBuffers {
        owner: event.entity,
        path: event.path.clone(),
    });
}

fn on_file_renamed(
    trigger: On<ExplorerFileRenamed>,
    mut states: Query<&mut ExplorerState>,
    mut commands: Commands,
) {
    let event = trigger.event();
    if let Ok(mut state) = states.get_mut(event.entity) {
        for open in &mut state.open_editors {
            if let Ok(suffix) = open.strip_prefix(&event.old_path) {
                *open = event.new_path.join(suffix);
            }
        }
    }
    commands.entity(event.entity).insert(OpenEditorsDirty);
    commands.queue(crate::host::parked_edits::RelocateBuffers {
        owner: event.entity,
        old_path: event.old_path.clone(),
        new_path: event.new_path.clone(),
    });
}
