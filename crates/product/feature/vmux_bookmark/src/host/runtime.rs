use std::collections::{HashMap, HashSet};

use bevy::ecs::relationship::Relationship;
use bevy::ecs::system::{Commands, SystemParam};
use bevy::prelude::Changed;
use bevy::prelude::*;
use vmux_api::PageIcon;
use vmux_ecs::bookmark::BookmarkRequestSet;
use vmux_ecs::page::PageManifest;
use vmux_ecs::{Bookmark, BookmarkOrder, NewTabRequest, OpenRequest, PageMetadata, Pin, Uuid};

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
                vmux_feature::command::CommandMessagePlugin {
                    registrations: &[CreateFolderRequest::COMMAND_MESSAGE],
                },
            ))
            .add_systems(
                Update,
                sync_metadata
                    .in_set(SyncPhase)
                    .run_if(any_with_component::<Bookmark>.or_else(any_with_component::<Pin>)),
            );
    }
}

#[derive(SystemParam)]
pub(super) struct BookmarkEntities<'w, 's> {
    ids: Query<'w, 's, (Entity, &'static Uuid)>,
    parents: Query<'w, 's, &'static ChildOf>,
    orders: Query<'w, 's, &'static BookmarkOrder>,
}

impl BookmarkEntities<'_, '_> {
    pub(super) fn new_uuid(&self) -> Uuid {
        Uuid(uuid::Uuid::new_v4().to_string())
    }

    pub(super) fn next_order(&self) -> BookmarkOrder {
        BookmarkOrder(
            self.orders
                .iter()
                .map(|order| order.0)
                .max()
                .map(|order| order + 1)
                .unwrap_or(0),
        )
    }

    pub(super) fn find(&self, target: &str) -> Option<Entity> {
        self.ids
            .iter()
            .find(|(_, id)| id.0 == target)
            .map(|(entity, _)| entity)
    }

    pub(super) fn uuid(&self, entity: Entity) -> Option<String> {
        self.ids.get(entity).ok().map(|(_, id)| id.0.clone())
    }

    pub(super) fn parent(&self, entity: Entity) -> Option<Entity> {
        self.parents.get(entity).ok().map(Relationship::get)
    }

    pub(super) fn can_parent(
        &self,
        folder: Entity,
        parent: Entity,
        pending: &HashMap<Entity, Option<Entity>>,
    ) -> bool {
        let mut current = Some(parent);
        let mut seen = HashSet::new();
        while let Some(entity) = current {
            if entity == folder || !seen.insert(entity) {
                return false;
            }
            current = pending
                .get(&entity)
                .copied()
                .unwrap_or_else(|| self.parent(entity));
        }
        true
    }
}

fn sync_metadata(
    pages: Query<&PageMetadata, (Changed<PageMetadata>, Without<Bookmark>, Without<Pin>)>,
    manifests: Query<Ref<PageManifest>>,
    bookmarks: Query<(Entity, Ref<PageMetadata>), Or<(With<Bookmark>, With<Pin>)>>,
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
        if let Some(url) = vmux_path::NavigationText::new(&metadata.url).native_root() {
            metadata.url = url.to_string();
        }
        if let Some(page) = metadata_by_url.get(&bookmark.url) {
            if bookmark.title == bookmark.url && !page.title.is_empty() {
                metadata.title.clone_from(&page.title);
            }
            if !page.icon.is_none() && bookmark.icon != page.icon {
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
            vmux_api::RoutePattern::new(manifest.url, manifest.owns_subtree)
                .specificity(&metadata.url)
                .is_some()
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
