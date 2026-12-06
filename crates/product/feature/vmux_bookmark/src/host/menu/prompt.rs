use bevy::prelude::*;
use vmux_api::bookmark::{BookmarkFolderCreateEffect, BookmarkMenuEffect, BookmarkRenameEffect};
use vmux_ecs::UiStateWrite;
use vmux_layout::state::LayoutUiState;

pub(super) struct BookmarkMenuInputPlugin;

impl Plugin for BookmarkMenuInputPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<NewFolderInputRequest>()
            .add_message::<RenameInputRequest>()
            .add_systems(Startup, spawn_input_revision)
            .add_systems(
                Update,
                begin_input.after(vmux_layout::bookmark::BookmarkRequestSet),
            );
    }
}

#[derive(Component, Default)]
struct BookmarkMenuInputRevision(u64);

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

fn spawn_input_revision(mut commands: Commands) {
    commands.spawn(BookmarkMenuInputRevision::default());
}

fn begin_input(
    mut new_folders: MessageReader<NewFolderInputRequest>,
    mut renames: MessageReader<RenameInputRequest>,
    mut revision: Single<&mut BookmarkMenuInputRevision>,
    mut commands: Commands,
) {
    for request in new_folders.read() {
        revision.0 = revision.0.wrapping_add(1);
        commands.trigger(UiStateWrite::<LayoutUiState>::from_event(
            request.webview,
            &BookmarkMenuEffect {
                create_folder: BookmarkFolderCreateEffect {
                    revision: revision.0,
                    parent: request.parent.clone(),
                },
                ..Default::default()
            },
        ));
    }
    for request in renames.read() {
        revision.0 = revision.0.wrapping_add(1);
        commands.trigger(UiStateWrite::<LayoutUiState>::from_event(
            request.webview,
            &BookmarkMenuEffect {
                rename: BookmarkRenameEffect {
                    revision: revision.0,
                    uuid: request.uuid.clone(),
                },
                ..Default::default()
            },
        ));
    }
}
