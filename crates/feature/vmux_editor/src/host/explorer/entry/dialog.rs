use std::path::Path;
use std::path::PathBuf;

use bevy::prelude::*;
use bevy_cef::prelude::UiInput;
use vmux_ecs::FileUiStateWrite;
use vmux_ecs::event::{
    ExplorerCreateDirectoryPromptRequest, ExplorerCreateFilePromptRequest,
    ExplorerDeletePromptRequest, ExplorerPromptDismissRequest, ExplorerPromptDraftRequest,
    ExplorerPromptState, ExplorerPromptSubmitRequest, ExplorerRenamePromptRequest,
};
use vmux_ecs::page::PageReady;

use super::{
    CreateDirectoryPrompt, CreateEntry, CreateFilePrompt, DeleteEntry, DeletePrompt, PromptDirty,
    PromptDraft, PromptTarget, RenameEntry, RenamePrompt,
};
use crate::host::editor::FileView;
use crate::host::explorer::{ExplorerTreeLookup, UsesExplorerTree};

pub(super) struct DialogPlugin;

impl Plugin for DialogPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (clear_prompt, project.after(clear_prompt)))
            .add_observer(open_file_prompt)
            .add_observer(open_directory_prompt)
            .add_observer(open_rename_prompt)
            .add_observer(open_delete_prompt)
            .add_observer(update_draft)
            .add_observer(submit_prompt)
            .add_observer(dismiss_prompt);
    }
}

fn open_file_prompt(
    trigger: On<UiInput<ExplorerCreateFilePromptRequest>>,
    views: Query<&UsesExplorerTree>,
    trees: ExplorerTreeLookup,
    mut commands: Commands,
) {
    let entity = trigger.event().webview;
    let Ok(tree_of) = views.get(entity) else {
        return;
    };
    let Some(parent) = trees.create_parent(tree_of.0, Path::new(&trigger.event().payload.path))
    else {
        return;
    };
    commands
        .entity(entity)
        .remove::<(
            CreateFilePrompt,
            CreateDirectoryPrompt,
            RenamePrompt,
            DeletePrompt,
            PromptTarget,
            PromptDraft,
        )>()
        .insert((
            CreateFilePrompt,
            PromptTarget {
                path: parent,
                name: String::new(),
            },
            PromptDraft::default(),
            PromptDirty,
        ));
}

fn open_directory_prompt(
    trigger: On<UiInput<ExplorerCreateDirectoryPromptRequest>>,
    views: Query<&UsesExplorerTree>,
    trees: ExplorerTreeLookup,
    mut commands: Commands,
) {
    let entity = trigger.event().webview;
    let Ok(tree_of) = views.get(entity) else {
        return;
    };
    let Some(parent) = trees.create_parent(tree_of.0, Path::new(&trigger.event().payload.path))
    else {
        return;
    };
    commands
        .entity(entity)
        .remove::<(
            CreateFilePrompt,
            CreateDirectoryPrompt,
            RenamePrompt,
            DeletePrompt,
            PromptTarget,
            PromptDraft,
        )>()
        .insert((
            CreateDirectoryPrompt,
            PromptTarget {
                path: parent,
                name: String::new(),
            },
            PromptDraft::default(),
            PromptDirty,
        ));
}

fn open_rename_prompt(trigger: On<UiInput<ExplorerRenamePromptRequest>>, mut commands: Commands) {
    let entity = trigger.event().webview;
    let request = &trigger.event().payload;
    commands
        .entity(entity)
        .remove::<(
            CreateFilePrompt,
            CreateDirectoryPrompt,
            RenamePrompt,
            DeletePrompt,
            PromptTarget,
            PromptDraft,
        )>()
        .insert((
            RenamePrompt,
            PromptTarget {
                path: PathBuf::from(&request.path),
                name: request.name.clone(),
            },
            PromptDraft(request.name.clone()),
            PromptDirty,
        ));
}

fn open_delete_prompt(trigger: On<UiInput<ExplorerDeletePromptRequest>>, mut commands: Commands) {
    let entity = trigger.event().webview;
    let request = &trigger.event().payload;
    commands
        .entity(entity)
        .remove::<(
            CreateFilePrompt,
            CreateDirectoryPrompt,
            RenamePrompt,
            DeletePrompt,
            PromptTarget,
            PromptDraft,
        )>()
        .insert((
            DeletePrompt,
            PromptTarget {
                path: PathBuf::from(&request.path),
                name: request.name.clone(),
            },
            PromptDraft::default(),
            PromptDirty,
        ));
}

fn update_draft(
    trigger: On<UiInput<ExplorerPromptDraftRequest>>,
    mut drafts: Query<&mut PromptDraft>,
    mut commands: Commands,
) {
    let entity = trigger.event().webview;
    let Ok(mut draft) = drafts.get_mut(entity) else {
        return;
    };
    if draft.0 == trigger.event().payload.draft {
        return;
    }
    draft.0.clone_from(&trigger.event().payload.draft);
    commands.entity(entity).insert(PromptDirty);
}

type Prompts<'w, 's> = Query<
    'w,
    's,
    (
        &'static PromptTarget,
        &'static PromptDraft,
        Option<&'static CreateFilePrompt>,
        Option<&'static CreateDirectoryPrompt>,
        Option<&'static RenamePrompt>,
        Option<&'static DeletePrompt>,
    ),
>;

fn submit_prompt(
    trigger: On<UiInput<ExplorerPromptSubmitRequest>>,
    prompts: Prompts,
    mut commands: Commands,
) {
    let entity = trigger.event().webview;
    let Ok((target, draft, create_file, create_directory, rename, delete)) = prompts.get(entity)
    else {
        return;
    };
    let name = draft.0.trim().to_string();
    if create_file.is_some() || create_directory.is_some() {
        if name.is_empty() {
            return;
        }
        commands.trigger(CreateEntry {
            entity,
            parent: target.path.clone(),
            name,
            is_dir: create_directory.is_some(),
        });
    } else if rename.is_some() {
        if name.is_empty() {
            return;
        }
        commands.trigger(RenameEntry {
            entity,
            path: target.path.clone(),
            name,
        });
    } else if delete.is_some() {
        commands.trigger(DeleteEntry {
            entity,
            path: target.path.clone(),
        });
    } else {
        return;
    }
    commands
        .entity(entity)
        .remove::<(
            CreateFilePrompt,
            CreateDirectoryPrompt,
            RenamePrompt,
            DeletePrompt,
            PromptTarget,
            PromptDraft,
        )>()
        .insert(PromptDirty);
}

fn dismiss_prompt(trigger: On<UiInput<ExplorerPromptDismissRequest>>, mut commands: Commands) {
    commands
        .entity(trigger.event().webview)
        .remove::<(
            CreateFilePrompt,
            CreateDirectoryPrompt,
            RenamePrompt,
            DeletePrompt,
            PromptTarget,
            PromptDraft,
        )>()
        .insert(PromptDirty);
}

fn clear_prompt(
    files: Query<Entity, (Changed<FileView>, With<PromptTarget>)>,
    mut commands: Commands,
) {
    for entity in &files {
        commands
            .entity(entity)
            .remove::<(
                CreateFilePrompt,
                CreateDirectoryPrompt,
                RenamePrompt,
                DeletePrompt,
                PromptTarget,
                PromptDraft,
            )>()
            .insert(PromptDirty);
    }
}

#[allow(clippy::type_complexity)]
fn project(
    prompts: Query<
        (
            Entity,
            Option<&PromptTarget>,
            Option<&PromptDraft>,
            Option<&CreateFilePrompt>,
            Option<&CreateDirectoryPrompt>,
            Option<&RenamePrompt>,
            Option<&DeletePrompt>,
        ),
        (With<PromptDirty>, With<PageReady>),
    >,
    browsers: crate::host::delivery::Surface,
    mut commands: Commands,
) {
    if !browsers.available() {
        return;
    }
    for (entity, target, draft, create_file, create_directory, rename, delete) in &prompts {
        if !browsers.can_emit_to(&entity) {
            continue;
        }
        let title_message_id = if create_file.is_some() {
            "editor-new-file"
        } else if create_directory.is_some() {
            "editor-new-folder"
        } else if rename.is_some() {
            "common-rename"
        } else if delete.is_some() {
            "common-delete"
        } else {
            ""
        };
        commands.trigger(FileUiStateWrite::from_event(
            entity,
            &ExplorerPromptState {
                open: !title_message_id.is_empty(),
                title_message_id: title_message_id.to_string(),
                name: target.map(|target| target.name.clone()).unwrap_or_default(),
                draft: draft.map(|draft| draft.0.clone()).unwrap_or_default(),
                destructive: delete.is_some(),
            },
        ));
        commands.entity(entity).remove::<PromptDirty>();
    }
}
