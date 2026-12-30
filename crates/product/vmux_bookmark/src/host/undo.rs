use std::marker::PhantomData;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use serde::{Deserialize, Serialize};
use vmux_contract::{Bookmark, BookmarkOrder, Folder, Pin};
use vmux_ecs::{
    Collapsed, PageMetadata, RecentsPlugin, RecentsSet, RecordRecent, RedoApplied, RemoveRecent,
    UndoApplied, UndoPlugin, UndoSet, Uuid,
};

use super::{BookmarkRequestSet, SyncPhase};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeletedBookmark {
    pub uuid: String,
    pub metadata: PageMetadata,
    pub order: u32,
    pub folder_uuid: Option<String>,
    pub was_pinned: bool,
    pub was_bookmarked: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeletedFolder {
    pub uuid: String,
    pub name: String,
    pub order: u32,
    pub parent_uuid: Option<String>,
    pub collapsed: bool,
    pub child_uuids: Vec<String>,
}

pub(super) struct BookmarkUndoPlugin;

impl Plugin for BookmarkUndoPlugin {
    fn build(&self, app: &mut App) {
        let entry_undo = UndoSet::of::<DeletedBookmark>();
        let folder_undo = UndoSet::of::<DeletedFolder>();
        let recents = RecentsSet::of::<String, PageMetadata>();
        app.add_plugins((
            UndoPlugin::<DeletedBookmark>::default(),
            UndoPlugin::<DeletedFolder>::default(),
            RecentsPlugin::<String, PageMetadata>::default(),
        ))
        .configure_sets(
            Update,
            (
                entry_undo.after(BookmarkRequestSet).before(recents),
                folder_undo.after(BookmarkRequestSet).before(SyncPhase),
                recents.after(BookmarkRequestSet).before(SyncPhase),
            ),
        )
        .add_systems(
            Update,
            (restore_entry, reapply_entry)
                .chain()
                .after(entry_undo)
                .before(recents),
        )
        .add_systems(
            Update,
            (restore_folder, reapply_folder)
                .chain()
                .after(folder_undo)
                .before(SyncPhase),
        );
    }
}

fn restore_entry(
    mut applied: PopulatedMessageReader<UndoApplied<DeletedBookmark>>,
    ids: Query<(Entity, &Uuid)>,
    folders: Query<(), With<Folder>>,
    mut recents: MessageWriter<RecordRecent<String, PageMetadata>>,
    mut commands: Commands,
) {
    for event in applied.read() {
        let deleted = &event.entry.payload;
        let folder_entity = deleted.folder_uuid.as_ref().and_then(|uuid| {
            let entity = ids
                .iter()
                .find(|(_, id)| id.0 == *uuid)
                .map(|(entity, _)| entity)?;
            folders.get(entity).ok().map(|_| entity)
        });
        if let Some(existing) = ids
            .iter()
            .find(|(_, id)| id.0 == deleted.uuid)
            .map(|(entity, _)| entity)
        {
            let mut entity = commands.entity(existing);
            if deleted.was_bookmarked {
                entity.insert(Bookmark);
            }
            if deleted.was_pinned {
                entity.insert(Pin);
            }
            if let Some(folder) = folder_entity {
                entity.insert(ChildOf(folder));
            }
        } else {
            let mut entity = commands.spawn((
                Uuid(deleted.uuid.clone()),
                deleted.metadata.clone(),
                BookmarkOrder(deleted.order),
            ));
            if deleted.was_bookmarked {
                entity.insert(Bookmark);
            }
            if deleted.was_pinned {
                entity.insert(Pin);
            }
            if let Some(folder) = folder_entity {
                entity.insert(ChildOf(folder));
            }
        }
        recents.write(RecordRecent {
            key: deleted.metadata.url.clone(),
            value: deleted.metadata.clone(),
        });
    }
}

fn reapply_entry(
    mut applied: PopulatedMessageReader<RedoApplied<DeletedBookmark>>,
    ids: Query<(Entity, &Uuid)>,
    bookmarks: Query<(), With<Bookmark>>,
    pinned: Query<(), With<Pin>>,
    mut recents: MessageWriter<RemoveRecent<String, PageMetadata>>,
    mut commands: Commands,
) {
    for event in applied.read() {
        let deleted = &event.entry.payload;
        if let Some(entity) = ids
            .iter()
            .find(|(_, id)| id.0 == deleted.uuid)
            .map(|(entity, _)| entity)
        {
            if bookmarks.get(entity).is_ok() && pinned.get(entity).is_ok() {
                commands
                    .entity(entity)
                    .remove::<Bookmark>()
                    .remove::<ChildOf>();
            } else {
                commands.entity(entity).despawn();
            }
        }
        recents.write(RemoveRecent {
            key: deleted.metadata.url.clone(),
            marker: PhantomData,
        });
    }
}

fn restore_folder(
    mut applied: PopulatedMessageReader<UndoApplied<DeletedFolder>>,
    ids: Query<(Entity, &Uuid)>,
    folders: Query<(), With<Folder>>,
    mut commands: Commands,
) {
    for event in applied.read() {
        let deleted = &event.entry.payload;
        if ids.iter().any(|(_, id)| id.0 == deleted.uuid) {
            continue;
        }
        let parent_entity = deleted.parent_uuid.as_ref().and_then(|uuid| {
            let entity = ids
                .iter()
                .find(|(_, id)| id.0 == *uuid)
                .map(|(entity, _)| entity)?;
            folders.get(entity).ok().map(|_| entity)
        });
        let mut spawned = commands.spawn((
            Folder,
            Uuid(deleted.uuid.clone()),
            Name::new(deleted.name.clone()),
            BookmarkOrder(deleted.order),
        ));
        if deleted.collapsed {
            spawned.insert(Collapsed);
        }
        if let Some(parent) = parent_entity {
            spawned.insert(ChildOf(parent));
        }
        let folder_entity = spawned.id();
        for child_uuid in &deleted.child_uuids {
            if let Some(child_entity) = ids
                .iter()
                .find(|(_, id)| id.0 == *child_uuid)
                .map(|(entity, _)| entity)
            {
                commands.entity(child_entity).insert(ChildOf(folder_entity));
            }
        }
    }
}

fn reapply_folder(
    mut applied: PopulatedMessageReader<RedoApplied<DeletedFolder>>,
    ids: Query<(Entity, &Uuid)>,
    parents: Query<&ChildOf>,
    folders: Query<(), With<Folder>>,
    children: Query<&Children>,
    mut commands: Commands,
) {
    for event in applied.read() {
        let deleted = &event.entry.payload;
        let Some(folder_entity) = ids
            .iter()
            .find(|(_, id)| id.0 == deleted.uuid)
            .map(|(entity, _)| entity)
        else {
            continue;
        };
        if folders.get(folder_entity).is_err() {
            continue;
        }
        let parent = parents.get(folder_entity).ok().map(Relationship::get);
        if let Ok(folder_children) = children.get(folder_entity) {
            for child in folder_children.iter() {
                if let Some(parent) = parent {
                    commands.entity(child).insert(ChildOf(parent));
                } else {
                    commands.entity(child).remove::<ChildOf>();
                }
            }
        }
        commands.entity(folder_entity).remove::<ChildOf>().despawn();
    }
}
