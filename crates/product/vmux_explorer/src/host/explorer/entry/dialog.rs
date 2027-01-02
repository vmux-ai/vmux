use std::path::{Path, PathBuf};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_cef::prelude::{Browsers, can_emit_to};
use vmux_contract::FileUiStateWrite;
use vmux_contract::event::{
    ExplorerCreateDirectoryPromptRequest, ExplorerCreateFilePromptRequest,
    ExplorerDeletePromptRequest, ExplorerDocument, ExplorerPromptDismissRequest,
    ExplorerPromptDraftRequest, ExplorerPromptState, ExplorerPromptSubmitRequest,
    ExplorerRenamePromptRequest,
};
use vmux_ecs::page::PageReady;
use vmux_ecs::{Dirty, TextDraft, UiEvent};

use super::{
    CreateDirectoryPrompt, CreateEntry, CreateFilePrompt, DeleteEntry, DeletePrompt, PromptTarget,
    RenameEntry, RenamePrompt,
};
use crate::host::explorer::{
    ExplorerDirectoryEntries, ExplorerTree, TreeDirectory, UsesExplorerTree,
};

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
    trigger: On<UiEvent<ExplorerCreateFilePromptRequest>>,
    views: Query<&UsesExplorerTree>,
    trees: Query<&ExplorerTree>,
    directories: Query<(&ChildOf, &TreeDirectory, Option<&ExplorerDirectoryEntries>)>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Ok(view) = views.get(entity) else {
        return;
    };
    let Ok(tree_state) = trees.get(view.0) else {
        return;
    };
    let root = tree_state.root.as_path();
    let selected = Path::new(&trigger.event().payload.path);
    let parent = if selected.as_os_str().is_empty() {
        root.to_path_buf()
    } else if selected == root
        || directories.iter().any(|(parent, dir, entries)| {
            parent.parent() == view.0
                && (dir.path == selected
                    || entries.is_some_and(|entries| {
                        entries
                            .0
                            .iter()
                            .any(|entry| entry.is_dir && Path::new(&entry.path) == selected)
                    }))
        })
    {
        selected.to_path_buf()
    } else {
        selected
            .parent()
            .filter(|parent| vmux_path::ScopedPath::try_from((root, *parent)).is_ok())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| root.to_path_buf())
    };
    commands
        .entity(entity)
        .remove::<(
            CreateFilePrompt,
            CreateDirectoryPrompt,
            RenamePrompt,
            DeletePrompt,
            PromptTarget,
            TextDraft,
        )>()
        .insert((
            CreateFilePrompt,
            PromptTarget {
                path: parent,
                name: String::new(),
            },
            TextDraft::default(),
            Dirty::<PromptTarget>::default(),
        ));
}

fn open_directory_prompt(
    trigger: On<UiEvent<ExplorerCreateDirectoryPromptRequest>>,
    views: Query<&UsesExplorerTree>,
    trees: Query<&ExplorerTree>,
    directories: Query<(&ChildOf, &TreeDirectory, Option<&ExplorerDirectoryEntries>)>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Ok(view) = views.get(entity) else {
        return;
    };
    let Ok(tree_state) = trees.get(view.0) else {
        return;
    };
    let root = tree_state.root.as_path();
    let selected = Path::new(&trigger.event().payload.path);
    let parent = if selected.as_os_str().is_empty() {
        root.to_path_buf()
    } else if selected == root
        || directories.iter().any(|(parent, dir, entries)| {
            parent.parent() == view.0
                && (dir.path == selected
                    || entries.is_some_and(|entries| {
                        entries
                            .0
                            .iter()
                            .any(|entry| entry.is_dir && Path::new(&entry.path) == selected)
                    }))
        })
    {
        selected.to_path_buf()
    } else {
        selected
            .parent()
            .filter(|parent| vmux_path::ScopedPath::try_from((root, *parent)).is_ok())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| root.to_path_buf())
    };
    commands
        .entity(entity)
        .remove::<(
            CreateFilePrompt,
            CreateDirectoryPrompt,
            RenamePrompt,
            DeletePrompt,
            PromptTarget,
            TextDraft,
        )>()
        .insert((
            CreateDirectoryPrompt,
            PromptTarget {
                path: parent,
                name: String::new(),
            },
            TextDraft::default(),
            Dirty::<PromptTarget>::default(),
        ));
}

fn open_rename_prompt(trigger: On<UiEvent<ExplorerRenamePromptRequest>>, mut commands: Commands) {
    let entity = trigger.event().page;
    let request = &trigger.event().payload;
    commands
        .entity(entity)
        .remove::<(
            CreateFilePrompt,
            CreateDirectoryPrompt,
            RenamePrompt,
            DeletePrompt,
            PromptTarget,
            TextDraft,
        )>()
        .insert((
            RenamePrompt,
            PromptTarget {
                path: PathBuf::from(&request.path),
                name: request.name.clone(),
            },
            TextDraft(request.name.clone()),
            Dirty::<PromptTarget>::default(),
        ));
}

fn open_delete_prompt(trigger: On<UiEvent<ExplorerDeletePromptRequest>>, mut commands: Commands) {
    let entity = trigger.event().page;
    let request = &trigger.event().payload;
    commands
        .entity(entity)
        .remove::<(
            CreateFilePrompt,
            CreateDirectoryPrompt,
            RenamePrompt,
            DeletePrompt,
            PromptTarget,
            TextDraft,
        )>()
        .insert((
            DeletePrompt,
            PromptTarget {
                path: PathBuf::from(&request.path),
                name: request.name.clone(),
            },
            TextDraft::default(),
            Dirty::<PromptTarget>::default(),
        ));
}

fn update_draft(
    trigger: On<UiEvent<ExplorerPromptDraftRequest>>,
    mut drafts: Query<&mut TextDraft>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Ok(mut draft) = drafts.get_mut(entity) else {
        return;
    };
    if draft.0 == trigger.event().payload.draft {
        return;
    }
    draft.0.clone_from(&trigger.event().payload.draft);
    commands
        .entity(entity)
        .insert(Dirty::<PromptTarget>::default());
}

fn submit_prompt(
    trigger: On<UiEvent<ExplorerPromptSubmitRequest>>,
    prompts: Query<(
        &PromptTarget,
        &TextDraft,
        Option<&CreateFilePrompt>,
        Option<&CreateDirectoryPrompt>,
        Option<&RenamePrompt>,
        Option<&DeletePrompt>,
    )>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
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
            TextDraft,
        )>()
        .insert(Dirty::<PromptTarget>::default());
}

fn dismiss_prompt(trigger: On<UiEvent<ExplorerPromptDismissRequest>>, mut commands: Commands) {
    commands
        .entity(trigger.event().page)
        .remove::<(
            CreateFilePrompt,
            CreateDirectoryPrompt,
            RenamePrompt,
            DeletePrompt,
            PromptTarget,
            TextDraft,
        )>()
        .insert(Dirty::<PromptTarget>::default());
}

fn clear_prompt(
    files: Populated<Entity, (Changed<ExplorerDocument>, With<PromptTarget>)>,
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
                TextDraft,
            )>()
            .insert(Dirty::<PromptTarget>::default());
    }
}

fn project(
    prompts: Populated<
        (
            Entity,
            Option<&PromptTarget>,
            Option<&TextDraft>,
            Option<&CreateFilePrompt>,
            Option<&CreateDirectoryPrompt>,
            Option<&RenamePrompt>,
            Option<&DeletePrompt>,
        ),
        (With<Dirty<PromptTarget>>, With<PageReady>),
    >,
    If(browsers): If<NonSend<Browsers>>,
    documents: Query<(), With<ExplorerDocument>>,
    mut commands: Commands,
) {
    for (entity, target, draft, create_file, create_directory, rename, delete) in &prompts {
        if !documents.contains(entity) || !can_emit_to(&browsers, &entity) {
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
        commands.entity(entity).remove::<Dirty<PromptTarget>>();
    }
}
