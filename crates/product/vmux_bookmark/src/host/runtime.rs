use std::collections::HashMap;

use bevy_app::prelude::*;
use bevy_ecs::prelude::Changed;
use bevy_ecs::prelude::*;
use bevy_ecs::system::Commands;
use vmux_api::PageIcon;
use vmux_contract::bookmark::BookmarkRequestSet;
use vmux_contract::{Bookmark, NewTabRequest, OpenRequest, Pin};
use vmux_ecs::PageMetadata;
use vmux_ecs::page::PageManifest;
use vmux_manifest::command::CommandMessagePlugin;

use super::editor::EditorPlugin;
use super::entry::EntryPlugin;
use super::folder::FolderPlugin;
use super::input::InputPlugin;
use super::request::{
    CreateFolderRequest, MoveFolderRequest, MovePinRequest, MoveRequest, PinRequest, PinUrlRequest,
    RemoveFolderRequest, RenameFolderRequest, RenameRequest, ReorderPinRequest,
    ShowBookmarkMenuRequest, ToggleFolderRequest, ToggleForUrlRequest, UnpinRequest,
};
use super::undo::BookmarkUndoPlugin;
use super::{AddRequest, EntryPhase, FolderPhase, PinPhase, RemoveRequest, SyncPhase};

pub(super) struct BookmarkRuntimePlugin;

impl Plugin for BookmarkRuntimePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<AddRequest>()
            .add_message::<RemoveRequest>()
            .add_message::<CreateFolderRequest>()
            .add_message::<MoveFolderRequest>()
            .add_message::<MovePinRequest>()
            .add_message::<MoveRequest>()
            .add_message::<PinRequest>()
            .add_message::<PinUrlRequest>()
            .add_message::<RemoveFolderRequest>()
            .add_message::<RenameFolderRequest>()
            .add_message::<RenameRequest>()
            .add_message::<ReorderPinRequest>()
            .add_message::<ShowBookmarkMenuRequest>()
            .add_message::<ToggleFolderRequest>()
            .add_message::<ToggleForUrlRequest>()
            .add_message::<UnpinRequest>()
            .add_message::<NewTabRequest>()
            .add_message::<OpenRequest>()
            .configure_sets(Update, (BookmarkRequestSet, SyncPhase).chain())
            .configure_sets(
                Update,
                (EntryPhase, FolderPhase, PinPhase)
                    .chain()
                    .in_set(BookmarkRequestSet),
            )
            .add_plugins((
                EditorPlugin,
                InputPlugin,
                EntryPlugin,
                FolderPlugin,
                BookmarkUndoPlugin,
                CommandMessagePlugin {
                    registrations: &[CreateFolderRequest::COMMAND_MESSAGE],
                },
            ))
            .add_systems(Update, sync_metadata.in_set(SyncPhase));
    }
}

fn sync_metadata(
    pages: Query<&PageMetadata, (Changed<PageMetadata>, Without<Bookmark>, Without<Pin>)>,
    manifests: Query<Ref<PageManifest>>,
    bookmarks: Populated<(Entity, Ref<PageMetadata>), Or<(With<Bookmark>, With<Pin>)>>,
    mut commands: Commands,
) {
    let manifests_changed = manifests
        .iter()
        .any(|manifest| manifest.is_added() || manifest.is_changed());
    let mut metadata_by_url = HashMap::new();
    for page in &pages {
        if page.url.is_empty() {
            continue;
        }
        metadata_by_url.insert(page.url.clone(), page.clone());
    }
    for (entity, bookmark) in &bookmarks {
        let mut metadata = PageMetadata::clone(&bookmark);
        if let Some(url) =
            vmux_path::NavigationAnalysis::from(vmux_path::NavigationText(&metadata.url))
                .native_root
        {
            metadata.url = url.to_string();
        }
        if let Some(page) = metadata_by_url.get(&bookmark.url) {
            if bookmark.title == bookmark.url && !page.title.is_empty() {
                metadata.title.clone_from(&page.title);
            }
            if page.icon != PageIcon::None && bookmark.icon != page.icon {
                metadata.icon.clone_from(&page.icon);
            }
        }
        if !manifests_changed
            && !bookmark.is_added()
            && !bookmark.is_changed()
            && metadata == *bookmark
        {
            continue;
        }
        let Some(manifest) = manifests.iter().find(|manifest| {
            bool::from(vmux_api::RouteMatch(
                vmux_api::RoutePattern::from((manifest.url, manifest.owns_subtree)),
                &metadata.url,
            ))
        }) else {
            if metadata != *bookmark {
                commands.entity(entity).insert(metadata);
            }
            continue;
        };
        if metadata.title == metadata.url
            || metadata.title == bookmark.url
            || metadata.url == "file://" && metadata.title == "Files"
        {
            metadata.title = manifest.title.to_string();
        }
        if let Some(icon) = manifest.icon
            && metadata.icon != PageIcon::Builtin(icon)
        {
            metadata.icon = PageIcon::Builtin(icon);
        }
        if metadata != *bookmark {
            commands.entity(entity).insert(metadata);
        }
    }
}
