use std::marker::PhantomData;

use bevy_app::prelude::*;
use bevy_ecs::entity::EntityHashSet;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_ecs::system::Commands;
use vmux_contract::{Bookmark, BookmarkOrder, Folder};
use vmux_ecs::{PageMetadata, Pin, RecordRecent, RecordUndo, RemoveRecent, Uuid};

use super::request::{
    MovePinRequest, MoveRequest, PinRequest, PinUrlRequest, RenameRequest, ReorderPinRequest,
    ToggleForUrlRequest, UnpinRequest,
};
use super::undo::DeletedBookmark;
use super::{AddRequest, EntryPhase, PinPhase, RemoveRequest};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum EntryStage {
    Toggle,
    Add,
    Remove,
    Mutate,
}

pub(super) struct EntryPlugin;

impl Plugin for EntryPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                EntryStage::Toggle,
                EntryStage::Add,
                EntryStage::Remove,
                EntryStage::Mutate,
            )
                .chain()
                .in_set(EntryPhase),
        )
        .add_systems(
            Update,
            (toggle, ApplyDeferred).chain().in_set(EntryStage::Toggle),
        )
        .add_systems(Update, (add, ApplyDeferred).chain().in_set(EntryStage::Add))
        .add_systems(
            Update,
            (remove, ApplyDeferred).chain().in_set(EntryStage::Remove),
        )
        .add_systems(
            Update,
            (rename, move_item, move_pin, reorder_pin)
                .chain()
                .in_set(EntryStage::Mutate),
        )
        .add_systems(Update, (pin, pin_url, unpin).chain().in_set(PinPhase));
    }
}

fn toggle(
    mut reader: PopulatedMessageReader<ToggleForUrlRequest>,
    orders: Query<&BookmarkOrder>,
    bookmarks: Query<(Entity, &PageMetadata), With<Bookmark>>,
    pinned: Query<(Entity, &PageMetadata), With<Pin>>,
    mut commands: Commands,
) {
    let mut next_order = orders
        .iter()
        .map(|order| order.0)
        .max()
        .map_or(0, |order| order + 1);
    let mut despawned = EntityHashSet::new();
    for request in reader.read() {
        let metadata = &request.metadata;
        let existing = bookmarks
            .iter()
            .find(|(entity, candidate)| {
                !despawned.contains(entity) && candidate.url == metadata.url
            })
            .map(|(entity, _)| entity);
        if let Some(entity) = existing {
            if pinned.get(entity).is_ok() {
                commands
                    .entity(entity)
                    .remove::<Bookmark>()
                    .remove::<ChildOf>();
            } else if despawned.insert(entity) {
                commands.entity(entity).despawn();
            }
        } else if let Some((entity, _)) = pinned.iter().find(|(entity, candidate)| {
            !despawned.contains(entity) && candidate.url == metadata.url
        }) {
            commands.entity(entity).insert((Bookmark, metadata.clone()));
        } else {
            commands.spawn((
                Bookmark,
                Uuid(uuid::Uuid::new_v4().to_string()),
                metadata.clone(),
                BookmarkOrder(next_order),
            ));
            next_order += 1;
        }
    }
}

pub(super) struct BookmarkUrlCheck(pub(super) bool);

impl From<&str> for BookmarkUrlCheck {
    fn from(url: &str) -> Self {
        let trimmed = url.trim();
        if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
            return Self(false);
        }
        let Some((scheme, _)) = trimmed.split_once("://") else {
            return Self(false);
        };
        Self(
            ["http", "https", "vmux", "file", "git"]
                .iter()
                .any(|allowed| scheme.eq_ignore_ascii_case(allowed)),
        )
    }
}

fn add(
    mut reader: PopulatedMessageReader<AddRequest>,
    ids: Query<(Entity, &Uuid)>,
    orders: Query<&BookmarkOrder>,
    bookmarks: Query<(Entity, &PageMetadata), With<Bookmark>>,
    pinned: Query<(Entity, &PageMetadata), With<Pin>>,
    folders: Query<(), With<Folder>>,
    mut recents: MessageWriter<RecordRecent<String, PageMetadata>>,
    mut commands: Commands,
) {
    let mut next_order = orders
        .iter()
        .map(|order| order.0)
        .max()
        .map_or(0, |order| order + 1);
    for request in reader.read() {
        if !BookmarkUrlCheck::from(request.metadata.url.as_str()).0 {
            continue;
        }
        let folder_entity = request.folder.as_ref().and_then(|folder_uuid| {
            let entity = ids
                .iter()
                .find(|(_, id)| id.0 == *folder_uuid)
                .map(|(entity, _)| entity)?;
            folders.get(entity).ok().map(|_| entity)
        });
        if request.folder.is_some() && folder_entity.is_none() {
            continue;
        }
        recents.write(RecordRecent {
            key: request.metadata.url.clone(),
            value: request.metadata.clone(),
        });
        if let Some((entity, _)) = bookmarks
            .iter()
            .find(|(_, metadata)| metadata.url == request.metadata.url)
        {
            let mut entity_commands = commands.entity(entity);
            entity_commands.insert(request.metadata.clone());
            if let Some(folder_entity) = folder_entity {
                entity_commands.insert(ChildOf(folder_entity));
            }
            continue;
        }
        if let Some((entity, _)) = pinned
            .iter()
            .find(|(_, metadata)| metadata.url == request.metadata.url)
        {
            let mut entity_commands = commands.entity(entity);
            entity_commands.insert((Bookmark, request.metadata.clone()));
            if let Some(folder_entity) = folder_entity {
                entity_commands.insert(ChildOf(folder_entity));
            }
            continue;
        }
        let mut entity = commands.spawn((
            Bookmark,
            Uuid(uuid::Uuid::new_v4().to_string()),
            request.metadata.clone(),
            BookmarkOrder(next_order),
        ));
        next_order += 1;
        if let Some(folder_entity) = folder_entity {
            entity.insert(ChildOf(folder_entity));
        }
    }
}

fn remove(
    mut reader: PopulatedMessageReader<RemoveRequest>,
    ids: Query<(Entity, &Uuid)>,
    parents: Query<&ChildOf>,
    bookmarks: Query<(&PageMetadata, Option<&BookmarkOrder>), With<Bookmark>>,
    pinned: Query<(&PageMetadata, Option<&BookmarkOrder>), With<Pin>>,
    mut undo: MessageWriter<RecordUndo<DeletedBookmark>>,
    mut recents: MessageWriter<RemoveRecent<String, PageMetadata>>,
    mut commands: Commands,
) {
    let mut despawned = EntityHashSet::new();
    for request in reader.read() {
        let Some(entity) = ids
            .iter()
            .find(|(_, id)| id.0 == request.uuid)
            .map(|(entity, _)| entity)
        else {
            continue;
        };
        if despawned.contains(&entity) {
            continue;
        }
        let bookmark = bookmarks.get(entity).ok();
        let pin = pinned.get(entity).ok();
        let Some((metadata, order)) = bookmark.or(pin) else {
            continue;
        };
        let folder_uuid = parents
            .get(entity)
            .ok()
            .map(Relationship::get)
            .and_then(|parent| ids.get(parent).ok())
            .map(|(_, id)| id.0.clone());
        undo.write(RecordUndo {
            label: metadata.title.clone(),
            payload: DeletedBookmark {
                uuid: request.uuid.clone(),
                metadata: metadata.clone(),
                order: order.map_or(0, |order| order.0),
                folder_uuid,
                was_pinned: pin.is_some(),
                was_bookmarked: bookmark.is_some(),
            },
        });
        recents.write(RemoveRecent {
            key: metadata.url.clone(),
            marker: PhantomData,
        });
        if bookmark.is_some() && pin.is_some() {
            commands
                .entity(entity)
                .remove::<Bookmark>()
                .remove::<ChildOf>();
        } else if despawned.insert(entity) {
            commands.entity(entity).despawn();
        }
    }
}

fn rename(
    mut reader: PopulatedMessageReader<RenameRequest>,
    ids: Query<(Entity, &Uuid)>,
    bookmarks: Query<&PageMetadata, With<Bookmark>>,
    mut commands: Commands,
) {
    for request in reader.read() {
        let name = request.name.trim();
        if name.is_empty() {
            continue;
        }
        if let Some(entity) = ids
            .iter()
            .find(|(_, id)| id.0 == request.uuid)
            .map(|(entity, _)| entity)
            && let Ok(metadata) = bookmarks.get(entity)
        {
            let mut metadata = metadata.clone();
            metadata.title = name.to_string();
            commands.entity(entity).insert(metadata);
        }
    }
}

fn move_item(
    mut reader: PopulatedMessageReader<MoveRequest>,
    ids: Query<(Entity, &Uuid)>,
    bookmarks: Query<(), With<Bookmark>>,
    folders: Query<(), With<Folder>>,
    mut commands: Commands,
) {
    for request in reader.read() {
        if let Some(entity) = ids
            .iter()
            .find(|(_, id)| id.0 == request.uuid)
            .map(|(entity, _)| entity)
            && bookmarks.get(entity).is_ok()
        {
            if let Some(folder_uuid) = &request.folder
                && let Some(folder_entity) = ids
                    .iter()
                    .find(|(_, id)| id.0 == *folder_uuid)
                    .map(|(entity, _)| entity)
                && folders.get(folder_entity).is_ok()
            {
                commands.entity(entity).insert(ChildOf(folder_entity));
            } else if request.folder.is_none() {
                commands.entity(entity).remove::<ChildOf>();
            }
        }
    }
}

fn move_pin(
    mut reader: PopulatedMessageReader<MovePinRequest>,
    ids: Query<(Entity, &Uuid)>,
    pinned: Query<(), With<Pin>>,
    folders: Query<(), With<Folder>>,
    mut commands: Commands,
) {
    for request in reader.read() {
        let folder_entity = request.folder.as_ref().and_then(|folder_uuid| {
            let entity = ids
                .iter()
                .find(|(_, id)| id.0 == *folder_uuid)
                .map(|(entity, _)| entity)?;
            folders.get(entity).ok().map(|_| entity)
        });
        if request.folder.is_some() && folder_entity.is_none() {
            continue;
        }
        if let Some(entity) = ids
            .iter()
            .find(|(_, id)| id.0 == request.uuid)
            .map(|(entity, _)| entity)
            && pinned.get(entity).is_ok()
        {
            let mut entity_commands = commands.entity(entity);
            entity_commands.insert(Bookmark);
            if let Some(folder_entity) = folder_entity {
                entity_commands.insert(ChildOf(folder_entity));
            } else {
                entity_commands.remove::<ChildOf>();
            }
        }
    }
}

fn reorder_pin(
    mut reader: PopulatedMessageReader<ReorderPinRequest>,
    pin_orders: Query<(Entity, &Uuid, &BookmarkOrder), With<Pin>>,
    mut commands: Commands,
) {
    let requests: Vec<_> = reader.read().cloned().collect();
    let mut pins = pin_orders
        .iter()
        .map(|(entity, uuid, order)| (entity, uuid.0.clone(), order.0))
        .collect::<Vec<_>>();
    pins.sort_by_key(|(entity, _, order)| (*order, entity.to_bits()));
    let mut order_values = Vec::with_capacity(pins.len());
    let mut prev: Option<u32> = None;
    for &(_, _, raw) in &pins {
        let next = prev.map_or(raw, |p| raw.max(p.saturating_add(1)));
        order_values.push(next);
        prev = Some(next);
    }
    let mut changed = false;
    for request in &requests {
        let Some(source_index) = pins.iter().position(|(_, id, _)| id == &request.uuid) else {
            continue;
        };
        let Some(target_index) = pins
            .iter()
            .position(|(_, id, _)| id == &request.target_uuid)
        else {
            continue;
        };
        if source_index == target_index {
            continue;
        }
        let moved = pins.remove(source_index);
        pins.insert(target_index, moved);
        changed = true;
    }
    if changed {
        for ((entity, _, _), order) in pins.into_iter().zip(order_values) {
            commands.entity(entity).insert(BookmarkOrder(order));
        }
    }
}

fn pin(
    mut reader: PopulatedMessageReader<PinRequest>,
    ids: Query<(Entity, &Uuid)>,
    bookmarks: Query<(), With<Bookmark>>,
    mut commands: Commands,
) {
    for request in reader.read() {
        if let Some(entity) = ids
            .iter()
            .find(|(_, id)| id.0 == request.uuid)
            .map(|(entity, _)| entity)
            && bookmarks.get(entity).is_ok()
        {
            commands.entity(entity).insert(Pin);
        }
    }
}

fn pin_url(
    mut reader: PopulatedMessageReader<PinUrlRequest>,
    orders: Query<&BookmarkOrder>,
    pinned: Query<(Entity, &PageMetadata), With<Pin>>,
    bookmarks: Query<(Entity, &PageMetadata), With<Bookmark>>,
    mut commands: Commands,
) {
    let mut next_order = orders
        .iter()
        .map(|order| order.0)
        .max()
        .map_or(0, |order| order + 1);
    for request in reader.read() {
        if !BookmarkUrlCheck::from(request.metadata.url.as_str()).0 {
            continue;
        }
        if let Some((entity, _)) = pinned
            .iter()
            .find(|(_, metadata)| metadata.url == request.metadata.url)
        {
            commands.entity(entity).insert(request.metadata.clone());
            continue;
        }
        if let Some((entity, _)) = bookmarks
            .iter()
            .find(|(_, metadata)| metadata.url == request.metadata.url)
        {
            commands
                .entity(entity)
                .insert((Pin, request.metadata.clone()));
            continue;
        }
        commands.spawn((
            Pin,
            Uuid(uuid::Uuid::new_v4().to_string()),
            request.metadata.clone(),
            BookmarkOrder(next_order),
        ));
        next_order += 1;
    }
}

fn unpin(
    mut reader: PopulatedMessageReader<UnpinRequest>,
    ids: Query<(Entity, &Uuid)>,
    pinned: Query<(), With<Pin>>,
    bookmarks: Query<(), With<Bookmark>>,
    mut commands: Commands,
) {
    for request in reader.read() {
        if let Some(entity) = ids
            .iter()
            .find(|(_, id)| id.0 == request.uuid)
            .map(|(entity, _)| entity)
            && pinned.get(entity).is_ok()
        {
            if bookmarks.get(entity).is_ok() {
                commands.entity(entity).remove::<Pin>();
            } else {
                commands.entity(entity).despawn();
            }
        }
    }
}
