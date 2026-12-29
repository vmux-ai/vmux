use std::collections::{HashMap, HashSet};

use bevy_app::prelude::*;
use bevy_ecs::entity::EntityHashSet;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_ecs::system::Commands;
use vmux_contract::{BookmarkOrder, Folder};
use vmux_ecs::{Collapsed, RecordUndo, Uuid};

use super::FolderPhase;
use super::request::{
    CreateFolderRequest, MoveFolderRequest, RemoveFolderRequest, RenameFolderRequest,
    ToggleFolderRequest,
};
use super::undo::DeletedFolder;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum FolderStage {
    Add,
    Reparent,
    Remove,
    Mutate,
}

pub(super) struct FolderPlugin;

impl Plugin for FolderPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                FolderStage::Add,
                FolderStage::Reparent,
                FolderStage::Remove,
                FolderStage::Mutate,
            )
                .chain()
                .in_set(FolderPhase),
        )
        .add_systems(
            Update,
            (add, ApplyDeferred).chain().in_set(FolderStage::Add),
        )
        .add_systems(
            Update,
            (reparent, ApplyDeferred)
                .chain()
                .in_set(FolderStage::Reparent),
        )
        .add_systems(
            Update,
            (remove, ApplyDeferred).chain().in_set(FolderStage::Remove),
        )
        .add_systems(Update, (rename, toggle).chain().in_set(FolderStage::Mutate));
    }
}

fn add(
    mut reader: PopulatedMessageReader<CreateFolderRequest>,
    ids: Query<(Entity, &Uuid)>,
    orders: Query<&BookmarkOrder>,
    folders: Query<(), With<Folder>>,
    mut commands: Commands,
) {
    let mut next_order = orders
        .iter()
        .map(|order| order.0)
        .max()
        .map_or(0, |order| order + 1);
    for request in reader.read() {
        let name = request.name.trim();
        if name.is_empty() {
            continue;
        }
        let parent_entity = if let Some(parent) = &request.parent {
            let Some(parent_entity) = ids
                .iter()
                .find(|(_, id)| id.0 == *parent)
                .map(|(entity, _)| entity)
            else {
                continue;
            };
            if folders.get(parent_entity).is_err() {
                continue;
            }
            Some(parent_entity)
        } else {
            None
        };
        let mut entity = commands.spawn((
            Folder,
            Uuid(uuid::Uuid::new_v4().to_string()),
            Name::new(name.to_string()),
            BookmarkOrder(next_order),
        ));
        next_order += 1;
        if let Some(parent_entity) = parent_entity {
            entity.insert(ChildOf(parent_entity));
        }
    }
}

fn reparent(
    mut reader: PopulatedMessageReader<MoveFolderRequest>,
    ids: Query<(Entity, &Uuid)>,
    parents: Query<&ChildOf>,
    folders: Query<(), With<Folder>>,
    mut commands: Commands,
) {
    let mut pending_parents = HashMap::<Entity, Option<Entity>>::new();
    for request in reader.read() {
        let Some(folder_entity) = ids
            .iter()
            .find(|(_, id)| id.0 == request.uuid)
            .map(|(entity, _)| entity)
        else {
            continue;
        };
        if folders.get(folder_entity).is_err() {
            continue;
        }
        if let Some(parent_uuid) = &request.parent {
            let Some(parent_entity) = ids
                .iter()
                .find(|(_, id)| id.0 == *parent_uuid)
                .map(|(entity, _)| entity)
            else {
                continue;
            };
            if folders.get(parent_entity).is_ok() {
                let mut current = Some(parent_entity);
                let mut seen = HashSet::new();
                let mut can_parent = true;
                while let Some(entity) = current {
                    if entity == folder_entity || !seen.insert(entity) {
                        can_parent = false;
                        break;
                    }
                    current = pending_parents
                        .get(&entity)
                        .copied()
                        .unwrap_or_else(|| parents.get(entity).ok().map(Relationship::get));
                }
                if can_parent {
                    pending_parents.insert(folder_entity, Some(parent_entity));
                    commands
                        .entity(folder_entity)
                        .insert(ChildOf(parent_entity));
                }
            }
        } else {
            pending_parents.insert(folder_entity, None);
            commands.entity(folder_entity).remove::<ChildOf>();
        }
    }
}

fn remove(
    mut reader: PopulatedMessageReader<RemoveFolderRequest>,
    ids: Query<(Entity, &Uuid)>,
    parents: Query<&ChildOf>,
    folders: Query<(&Uuid, &Name, Option<&BookmarkOrder>, Has<Collapsed>), With<Folder>>,
    children: Query<&Children>,
    mut undo: MessageWriter<RecordUndo<DeletedFolder>>,
    mut commands: Commands,
) {
    let mut removed = EntityHashSet::new();
    let mut to_remove = Vec::new();
    for request in reader.read() {
        if let Some(folder_entity) = ids
            .iter()
            .find(|(_, id)| id.0 == request.uuid)
            .map(|(entity, _)| entity)
            && folders.get(folder_entity).is_ok()
            && removed.insert(folder_entity)
        {
            to_remove.push(folder_entity);
        }
    }
    for folder_entity in to_remove {
        let mut parent = parents.get(folder_entity).ok().map(Relationship::get);
        while let Some(ancestor) = parent
            && removed.contains(&ancestor)
        {
            parent = parents.get(ancestor).ok().map(Relationship::get);
        }
        let mut child_uuids = Vec::new();
        if let Ok(folder_children) = children.get(folder_entity) {
            for child in folder_children.iter() {
                if removed.contains(&child) {
                    continue;
                }
                if let Ok((_, child_uuid)) = ids.get(child) {
                    child_uuids.push(child_uuid.0.clone());
                }
                if let Some(parent) = parent {
                    commands.entity(child).insert(ChildOf(parent));
                } else {
                    commands.entity(child).remove::<ChildOf>();
                }
            }
        }
        if let Ok((uuid, name, order, collapsed)) = folders.get(folder_entity) {
            let parent_uuid = parent
                .and_then(|ancestor| ids.get(ancestor).ok())
                .map(|(_, id)| id.0.clone());
            undo.write(RecordUndo {
                label: name.as_str().to_string(),
                payload: DeletedFolder {
                    uuid: uuid.0.clone(),
                    name: name.as_str().to_string(),
                    order: order.map_or(0, |order| order.0),
                    parent_uuid,
                    collapsed,
                    child_uuids,
                },
            });
        }
        commands.entity(folder_entity).remove::<ChildOf>().despawn();
    }
}

fn rename(
    mut reader: PopulatedMessageReader<RenameFolderRequest>,
    ids: Query<(Entity, &Uuid)>,
    folders: Query<(), With<Folder>>,
    mut commands: Commands,
) {
    for request in reader.read() {
        let name = request.name.trim();
        if name.is_empty() {
            continue;
        }
        if let Some(folder_entity) = ids
            .iter()
            .find(|(_, id)| id.0 == request.uuid)
            .map(|(entity, _)| entity)
            && folders.get(folder_entity).is_ok()
        {
            commands
                .entity(folder_entity)
                .insert(Name::new(name.to_string()));
        }
    }
}

fn toggle(
    mut reader: PopulatedMessageReader<ToggleFolderRequest>,
    ids: Query<(Entity, &Uuid)>,
    folders: Query<(), With<Folder>>,
    collapsed: Query<(), With<Collapsed>>,
    mut commands: Commands,
) {
    for request in reader.read() {
        if let Some(folder_entity) = ids
            .iter()
            .find(|(_, id)| id.0 == request.uuid)
            .map(|(entity, _)| entity)
            && folders.get(folder_entity).is_ok()
        {
            if collapsed.get(folder_entity).is_ok() {
                commands.entity(folder_entity).remove::<Collapsed>();
            } else {
                commands.entity(folder_entity).insert(Collapsed);
            }
        }
    }
}
