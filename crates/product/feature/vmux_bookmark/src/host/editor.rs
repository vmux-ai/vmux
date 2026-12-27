use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::Commands;
use vmux_api::bookmark::{
    BookmarkEditCloseRequest, BookmarkEditInputRequest, BookmarkEditState,
    BookmarkEditSubmitRequest, BookmarkFolderEditOpenRequest, BookmarkFolderEditState,
    BookmarkRenameEditOpenRequest, BookmarkRenameEditState,
};
use vmux_contract::bookmark::BookmarkEditProjection;
use vmux_ecs::{UiEvent, UiIpcEventPlugin};

use super::request::{CreateFolderRequest, RenameFolderRequest, RenameRequest};

pub(super) struct EditorPlugin;

impl Plugin for EditorPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiIpcEventPlugin::<(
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
            .add_observer(close);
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

fn open_folder(trigger: On<UiEvent<BookmarkFolderEditOpenRequest>>, mut commands: Commands) {
    let event = trigger.event();
    let state = BookmarkFolderEditState {
        open: true,
        parent: event.payload.parent.clone(),
        draft: event.payload.draft.clone(),
    };
    commands
        .entity(event.page)
        .remove::<BookmarkRenameEditor>()
        .insert((
            BookmarkFolderEditor {
                parent: state.parent.clone(),
                draft: state.draft.clone(),
            },
            BookmarkEditProjection(BookmarkEditState {
                create: state,
                ..Default::default()
            }),
        ));
}

fn open_rename(trigger: On<UiEvent<BookmarkRenameEditOpenRequest>>, mut commands: Commands) {
    let event = trigger.event();
    let state = BookmarkRenameEditState {
        open: true,
        uuid: event.payload.uuid.clone(),
        folder: event.payload.folder,
        draft: event.payload.draft.clone(),
    };
    commands
        .entity(event.page)
        .remove::<BookmarkFolderEditor>()
        .insert((
            BookmarkRenameEditor {
                uuid: state.uuid.clone(),
                folder: state.folder,
                draft: state.draft.clone(),
            },
            BookmarkEditProjection(BookmarkEditState {
                rename: state,
                ..Default::default()
            }),
        ));
}

fn draft(
    trigger: On<UiEvent<BookmarkEditInputRequest>>,
    mut editors: Query<(
        Option<&mut BookmarkFolderEditor>,
        Option<&mut BookmarkRenameEditor>,
    )>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let Ok((folder, rename)) = editors.get_mut(event.page) else {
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
    commands
        .entity(event.page)
        .insert(BookmarkEditProjection(state));
}

fn submit(
    trigger: On<UiEvent<BookmarkEditSubmitRequest>>,
    editors: Query<(Option<&BookmarkFolderEditor>, Option<&BookmarkRenameEditor>)>,
    mut create: MessageWriter<CreateFolderRequest>,
    mut rename_folder: MessageWriter<RenameFolderRequest>,
    mut rename_bookmark: MessageWriter<RenameRequest>,
    mut commands: Commands,
) {
    let webview = trigger.event_target();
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
        .remove::<BookmarkRenameEditor>()
        .insert(BookmarkEditProjection(BookmarkEditState::default()));
}

fn close(trigger: On<UiEvent<BookmarkEditCloseRequest>>, mut commands: Commands) {
    let webview = trigger.event_target();
    commands
        .entity(webview)
        .remove::<BookmarkFolderEditor>()
        .remove::<BookmarkRenameEditor>()
        .insert(BookmarkEditProjection(BookmarkEditState::default()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rename_editor_updates_projection_and_submits_rename() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            EditorPlugin,
        ))
        .add_message::<CreateFolderRequest>()
        .add_message::<RenameFolderRequest>()
        .add_message::<RenameRequest>();
        let webview = app.world_mut().spawn_empty().id();

        app.world_mut().trigger(UiEvent {
            page: webview,
            payload: BookmarkRenameEditOpenRequest {
                uuid: "bm-1".into(),
                folder: false,
                draft: "Docs".into(),
            },
        });
        app.update();

        let projection = app
            .world()
            .get::<BookmarkEditProjection>(webview)
            .expect("rename editor projection set");
        assert!(projection.0.rename.open);
        assert_eq!(projection.0.rename.uuid, "bm-1");
        assert_eq!(projection.0.rename.draft, "Docs");

        app.world_mut().trigger(UiEvent {
            page: webview,
            payload: BookmarkEditInputRequest {
                draft: "Updated Docs".into(),
            },
        });
        app.world_mut().trigger(UiEvent {
            page: webview,
            payload: BookmarkEditSubmitRequest,
        });
        app.update();

        let renames: Vec<RenameRequest> = app
            .world_mut()
            .resource_mut::<Messages<RenameRequest>>()
            .drain()
            .collect();
        assert_eq!(
            renames,
            vec![RenameRequest {
                uuid: "bm-1".into(),
                name: "Updated Docs".into(),
            }]
        );
        let cleared = app
            .world()
            .get::<BookmarkEditProjection>(webview)
            .expect("projection cleared");
        assert!(!cleared.0.rename.open);
    }
}
