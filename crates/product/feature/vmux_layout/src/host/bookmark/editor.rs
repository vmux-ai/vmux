use bevy::ecs::system::Commands;
use bevy::prelude::*;
use bevy_cef::prelude::{UiEventPlugin, UiInput};
use vmux_api::bookmark::{
    BookmarkEditCloseRequest, BookmarkEditInputRequest, BookmarkEditState,
    BookmarkEditSubmitRequest, BookmarkFolderEditOpenRequest, BookmarkFolderEditState,
    BookmarkRenameEditOpenRequest, BookmarkRenameEditState,
};
use vmux_ecs::{Folder, PageMetadata, UiStateWrite, Uuid};

use super::request::{CreateFolderRequest, RenameFolderRequest, RenameRequest};

pub(super) struct EditorPlugin;

impl Plugin for EditorPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiEventPlugin::<(
            BookmarkFolderEditOpenRequest,
            BookmarkRenameEditOpenRequest,
            BookmarkEditInputRequest,
            BookmarkEditSubmitRequest,
            BookmarkEditCloseRequest,
        )>::default())
            .add_observer(open_folder)
            .add_observer(open_rename)
            .add_observer(draft)
            .add_observer(submit)
            .add_observer(close)
            .add_observer(menu);
    }
}

#[derive(Component)]
struct BookmarkFolderEditor {
    parent: Option<String>,
    draft: String,
}

#[derive(Component)]
struct BookmarkRenameEditor {
    uuid: String,
    folder: bool,
    draft: String,
}

#[derive(Component, Default)]
struct BookmarkMenuRevisions {
    create: u64,
    rename: u64,
}

fn open_folder(trigger: On<UiInput<BookmarkFolderEditOpenRequest>>, mut commands: Commands) {
    let event = trigger.event();
    let state = BookmarkFolderEditState {
        open: true,
        parent: event.payload.parent.clone(),
        draft: event.payload.draft.clone(),
    };
    commands
        .entity(event.webview)
        .remove::<BookmarkRenameEditor>()
        .insert(BookmarkFolderEditor {
            parent: state.parent.clone(),
            draft: state.draft.clone(),
        });
    commands.trigger(UiStateWrite::<crate::state::LayoutUiState>::from_event(
        event.webview,
        &BookmarkEditState {
            create: state,
            ..Default::default()
        },
    ));
}

fn open_rename(trigger: On<UiInput<BookmarkRenameEditOpenRequest>>, mut commands: Commands) {
    let event = trigger.event();
    let state = BookmarkRenameEditState {
        open: true,
        uuid: event.payload.uuid.clone(),
        folder: event.payload.folder,
        draft: event.payload.draft.clone(),
    };
    commands
        .entity(event.webview)
        .remove::<BookmarkFolderEditor>()
        .insert(BookmarkRenameEditor {
            uuid: state.uuid.clone(),
            folder: state.folder,
            draft: state.draft.clone(),
        });
    commands.trigger(UiStateWrite::<crate::state::LayoutUiState>::from_event(
        event.webview,
        &BookmarkEditState {
            rename: state,
            ..Default::default()
        },
    ));
}

fn draft(
    trigger: On<UiInput<BookmarkEditInputRequest>>,
    mut editors: Query<(
        Option<&mut BookmarkFolderEditor>,
        Option<&mut BookmarkRenameEditor>,
    )>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let Ok((folder, rename)) = editors.get_mut(event.webview) else {
        return;
    };
    let mut state = BookmarkEditState::default();
    if let Some(mut folder) = folder {
        folder.draft.clone_from(&event.payload.draft);
        state.create = BookmarkFolderEditState {
            open: true,
            parent: folder.parent.clone(),
            draft: folder.draft.clone(),
        };
    }
    if let Some(mut rename) = rename {
        rename.draft.clone_from(&event.payload.draft);
        state.rename = BookmarkRenameEditState {
            open: true,
            uuid: rename.uuid.clone(),
            folder: rename.folder,
            draft: rename.draft.clone(),
        };
    }
    commands.trigger(UiStateWrite::<crate::state::LayoutUiState>::from_event(
        event.webview,
        &state,
    ));
}

fn submit(
    trigger: On<UiInput<BookmarkEditSubmitRequest>>,
    editors: Query<(Option<&BookmarkFolderEditor>, Option<&BookmarkRenameEditor>)>,
    mut create: MessageWriter<CreateFolderRequest>,
    mut rename_folder: MessageWriter<RenameFolderRequest>,
    mut rename_bookmark: MessageWriter<RenameRequest>,
    mut commands: Commands,
) {
    let webview = trigger.event().webview;
    let Ok((folder, rename)) = editors.get(webview) else {
        return;
    };
    if let Some(folder) = folder {
        let name = folder.draft.trim();
        if !name.is_empty() {
            create.write(CreateFolderRequest {
                name: name.to_string(),
                parent: folder.parent.clone(),
            });
        }
    }
    if let Some(rename) = rename {
        let name = rename.draft.trim();
        if !name.is_empty() {
            if rename.folder {
                rename_folder.write(RenameFolderRequest {
                    uuid: rename.uuid.clone(),
                    name: name.to_string(),
                });
            } else {
                rename_bookmark.write(RenameRequest {
                    uuid: rename.uuid.clone(),
                    name: name.to_string(),
                });
            }
        }
    }
    commands
        .entity(webview)
        .remove::<BookmarkFolderEditor>()
        .remove::<BookmarkRenameEditor>();
    commands.trigger(UiStateWrite::<crate::state::LayoutUiState>::from_event(
        webview,
        &BookmarkEditState::default(),
    ));
}

fn close(trigger: On<UiInput<BookmarkEditCloseRequest>>, mut commands: Commands) {
    let webview = trigger.event().webview;
    commands
        .entity(webview)
        .remove::<BookmarkFolderEditor>()
        .remove::<BookmarkRenameEditor>();
    commands.trigger(UiStateWrite::<crate::state::LayoutUiState>::from_event(
        webview,
        &BookmarkEditState::default(),
    ));
}

fn menu(
    trigger: On<UiStateWrite<crate::state::LayoutUiState>>,
    handled: Query<&BookmarkMenuRevisions>,
    entries: Query<(&Uuid, Option<&Name>, Option<&PageMetadata>, Has<Folder>)>,
    mut commands: Commands,
) {
    let Some(effect) = vmux_ecs::UiStateWriteOps(trigger.event())
        .update()
        .bookmark_menu
        .as_ref()
    else {
        return;
    };
    let webview = vmux_ecs::UiStateWriteOps(trigger.event()).webview();
    let current = handled.get(webview).ok();
    let mut revisions = BookmarkMenuRevisions {
        create: current.map_or(0, |value| value.create),
        rename: current.map_or(0, |value| value.rename),
    };
    if effect.create_folder.revision > revisions.create {
        revisions.create = effect.create_folder.revision;
        commands.trigger(UiInput {
            webview,
            payload: BookmarkFolderEditOpenRequest {
                parent: effect.create_folder.parent.clone(),
                draft: vmux_ui::i18n::translate("layout-new-folder"),
            },
        });
    }
    if effect.rename.revision > revisions.rename {
        revisions.rename = effect.rename.revision;
        if let Some((_, name, metadata, folder)) = entries
            .iter()
            .find(|(uuid, _, _, _)| uuid.0 == effect.rename.uuid)
        {
            let draft = if folder {
                name.map(ToString::to_string)
            } else {
                metadata
                    .map(|meta| {
                        if meta.title.is_empty() {
                            meta.url.clone()
                        } else {
                            meta.title.clone()
                        }
                    })
                    .or_else(|| name.map(ToString::to_string))
            };
            if let Some(draft) = draft {
                commands.trigger(UiInput {
                    webview,
                    payload: BookmarkRenameEditOpenRequest {
                        uuid: effect.rename.uuid.clone(),
                        folder,
                        draft,
                    },
                });
            }
        }
    }
    commands.entity(webview).insert(revisions);
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_api::bookmark::{BookmarkMenuEffect, BookmarkRenameEffect};
    use vmux_ecs::Bookmark;

    #[test]
    fn rename_menu_effect_opens_editor_for_bookmark_with_page_metadata() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, EditorPlugin))
            .add_message::<CreateFolderRequest>()
            .add_message::<RenameFolderRequest>()
            .add_message::<RenameRequest>();
        let webview = app.world_mut().spawn_empty().id();
        app.world_mut().spawn((
            Bookmark,
            Uuid("bm-1".into()),
            PageMetadata {
                title: "Docs".into(),
                url: "https://docs.test".into(),
                ..default()
            },
        ));
        app.world_mut().spawn((
            Bookmark,
            Uuid("bm-2".into()),
            PageMetadata {
                title: String::new(),
                url: "https://fallback.test".into(),
                ..default()
            },
        ));

        app.world_mut()
            .trigger(UiStateWrite::<crate::state::LayoutUiState>::from_event(
                webview,
                &BookmarkMenuEffect {
                    rename: BookmarkRenameEffect {
                        revision: 1,
                        uuid: "bm-1".into(),
                    },
                    ..Default::default()
                },
            ));
        app.update();

        let editor = app
            .world()
            .get::<BookmarkRenameEditor>(webview)
            .expect("rename editor opened for bookmark");
        assert_eq!(editor.uuid, "bm-1");
        assert!(!editor.folder);
        assert_eq!(editor.draft, "Docs");

        app.world_mut()
            .trigger(UiStateWrite::<crate::state::LayoutUiState>::from_event(
                webview,
                &BookmarkMenuEffect {
                    rename: BookmarkRenameEffect {
                        revision: 2,
                        uuid: "bm-2".into(),
                    },
                    ..Default::default()
                },
            ));
        app.update();

        let editor = app
            .world()
            .get::<BookmarkRenameEditor>(webview)
            .expect("rename editor opened with url fallback");
        assert_eq!(editor.uuid, "bm-2");
        assert!(!editor.folder);
        assert_eq!(editor.draft, "https://fallback.test");
    }
}
