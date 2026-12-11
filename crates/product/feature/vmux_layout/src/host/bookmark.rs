use std::collections::{HashMap, HashSet};

use bevy::ecs::relationship::Relationship;
use bevy::ecs::system::{Commands, SystemParam};
use bevy::prelude::Changed;
use bevy::prelude::*;
use vmux_api::PageIcon;
pub use vmux_api::bookmark::{
    BookmarkAddRequest as AddRequest, BookmarkRemoveRequest as RemoveRequest,
};
use vmux_command::CommandRuntimePlugin;
use vmux_ecs::page::PageManifest;
use vmux_ecs::{Bookmark, BookmarkOrder, PageMetadata, Pin, Uuid};
#[cfg(test)]
use vmux_feature::manifest::FeaturePlugin;

use crate::stack::{ActiveTabParam, LayoutFocus, Stack};

use super::command::LayoutRequestSet;
use editor::EditorPlugin;
use entry::EntryPlugin;
use folder::FolderPlugin;
use input::InputPlugin;
pub use request::{
    BookmarkContextMenuActive, BookmarkMenuKind, BookmarkMenuTarget, BookmarkTextInputActive,
    CreateFolderRequest, MoveFolderRequest, MovePinRequest, MoveRequest, PinRequest, PinUrlRequest,
    RemoveFolderRequest, RenameFolderRequest, RenameRequest, ReorderPinRequest,
    ShowBookmarkMenuRequest, ToggleFolderRequest, ToggleForUrlRequest, UnpinRequest,
};
use request::{BookmarkPinActiveRequest, BookmarkToggleActiveRequest};

mod editor;
mod entry;
mod folder;
mod input;
mod request;
#[cfg(test)]
mod tests;

pub struct BookmarkPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BookmarkRequestSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct CommandPhase;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct EntryPhase;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct FolderPhase;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct PinPhase;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct SyncPhase;

impl Plugin for BookmarkPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(test)]
        app.add_plugins(FeaturePlugin::<crate::Feature>::default());
        if !app.is_plugin_added::<CommandRuntimePlugin>() {
            app.add_plugins(CommandRuntimePlugin);
        }
        app.add_message::<crate::NewTabRequest>()
            .add_message::<BookmarkToggleActiveRequest>()
            .add_message::<BookmarkPinActiveRequest>()
            .add_message::<CreateFolderRequest>()
            .add_message::<ShowBookmarkMenuRequest>()
            .configure_sets(
                Update,
                (CommandPhase, BookmarkRequestSet, SyncPhase).chain(),
            )
            .configure_sets(Update, CommandPhase.in_set(LayoutRequestSet::Handle))
            .configure_sets(
                Update,
                (EntryPhase, FolderPhase, PinPhase)
                    .chain()
                    .in_set(BookmarkRequestSet),
            )
            .add_plugins((EditorPlugin, InputPlugin, EntryPlugin, FolderPlugin))
            .add_systems(Update, commands.in_set(CommandPhase))
            .add_systems(Update, sync_metadata.in_set(SyncPhase));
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

    pub(super) fn parent(&self, entity: Entity) -> Option<Entity> {
        self.parents.get(entity).ok().map(Relationship::get)
    }

    pub(super) fn can_parent(
        &self,
        folder: Entity,
        parent: Entity,
        pending: &std::collections::HashMap<Entity, Option<Entity>>,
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
    pages: Query<
        &PageMetadata,
        (
            With<Stack>,
            Changed<PageMetadata>,
            Without<Bookmark>,
            Without<Pin>,
        ),
    >,
    manifests: Query<Ref<PageManifest>>,
    bookmarks: Query<
        (Entity, Ref<PageMetadata>),
        (Or<(With<Bookmark>, With<Pin>)>, Without<Stack>),
    >,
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
        let Some(manifest) = manifests
            .iter()
            .find(|manifest| vmux_ecs::page::PageManifestOps(manifest).answers_for(&metadata.url))
        else {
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

fn commands(
    mut toggles: MessageReader<BookmarkToggleActiveRequest>,
    mut pins: MessageReader<BookmarkPinActiveRequest>,
    active_tab_param: ActiveTabParam,
    focus: LayoutFocus,
    stack_meta: Query<&PageMetadata, With<Stack>>,
    mut toggle_requests: MessageWriter<ToggleForUrlRequest>,
    mut pin_requests: MessageWriter<PinUrlRequest>,
) {
    let toggle_count = toggles.read().count();
    let pin_count = pins.read().count();
    if toggle_count == 0 && pin_count == 0 {
        return;
    }
    let (_, _, Some(stack)) = focus.resolve(active_tab_param.get()) else {
        return;
    };
    let Ok(meta) = stack_meta.get(stack) else {
        return;
    };
    if meta.url.is_empty() {
        return;
    }
    for _ in 0..toggle_count {
        toggle_requests.write(ToggleForUrlRequest {
            metadata: meta.clone(),
        });
    }
    for _ in 0..pin_count {
        pin_requests.write(PinUrlRequest {
            metadata: meta.clone(),
        });
    }
}
