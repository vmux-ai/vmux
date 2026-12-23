use bevy::prelude::*;
use vmux_api::bookmark::{BookmarkFolderEditOpenRequest, BookmarkRenameEditOpenRequest};
use vmux_ecs::{Folder, PageMetadata, UiEvent, Uuid};

pub(super) struct BookmarkMenuInputPlugin;

impl Plugin for BookmarkMenuInputPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<NewFolderInputRequest>()
            .add_message::<RenameInputRequest>()
            .add_systems(
                Update,
                (
                    begin_new_folder.run_if(on_message::<NewFolderInputRequest>),
                    begin_rename.run_if(on_message::<RenameInputRequest>),
                )
                    .after(super::super::BookmarkRequestSet),
            );
    }
}

#[derive(Message, Clone)]
pub(super) struct NewFolderInputRequest {
    pub(super) webview: Entity,
    pub(super) parent: Option<String>,
}

#[derive(Message, Clone)]
pub(super) struct RenameInputRequest {
    pub(super) webview: Entity,
    pub(super) uuid: String,
}

fn begin_new_folder(mut new_folders: MessageReader<NewFolderInputRequest>, mut commands: Commands) {
    for request in new_folders.read() {
        commands.trigger(UiEvent {
            page: request.webview,
            payload: BookmarkFolderEditOpenRequest {
                parent: request.parent.clone(),
                draft: vmux_i18n::translate("layout-new-folder"),
            },
        });
    }
}

fn begin_rename(
    mut renames: MessageReader<RenameInputRequest>,
    entries: Query<(&Uuid, Option<&Name>, Option<&PageMetadata>, Has<Folder>)>,
    mut commands: Commands,
) {
    for request in renames.read() {
        let Some((_, name, metadata, folder)) = entries
            .iter()
            .find(|(uuid, _, _, _)| uuid.0 == request.uuid)
        else {
            continue;
        };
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
            commands.trigger(UiEvent {
                page: request.webview,
                payload: BookmarkRenameEditOpenRequest {
                    uuid: request.uuid.clone(),
                    folder,
                    draft,
                },
            });
        }
    }
}
