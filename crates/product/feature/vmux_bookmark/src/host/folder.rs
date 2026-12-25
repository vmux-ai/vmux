use bevy::ecs::entity::EntityHashSet;
use bevy::ecs::system::Commands;
use bevy::prelude::*;
use vmux_ecs::{BookmarkOrder, Collapsed, Folder, RecordUndo, Uuid};

use super::request::{
    CreateFolderRequest, MoveFolderRequest, RemoveFolderRequest, RenameFolderRequest,
    ToggleFolderRequest,
};
use super::undo::DeletedFolder;
use super::{BookmarkEntities, FolderPhase};

pub(super) struct FolderPlugin;

impl Plugin for FolderPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                add.run_if(on_message::<CreateFolderRequest>),
                ApplyDeferred,
                reparent.run_if(on_message::<MoveFolderRequest>),
                ApplyDeferred,
                remove.run_if(on_message::<RemoveFolderRequest>),
                ApplyDeferred,
                rename.run_if(on_message::<RenameFolderRequest>),
                toggle.run_if(on_message::<ToggleFolderRequest>),
            )
                .chain()
                .in_set(FolderPhase),
        );
    }
}

fn add(
    mut reader: MessageReader<CreateFolderRequest>,
    entities: BookmarkEntities,
    folders: Query<(), With<Folder>>,
    mut commands: Commands,
) {
    for request in reader.read() {
        let name = request.name.trim();
        if name.is_empty() {
            continue;
        }
        let parent_entity = if let Some(parent) = &request.parent {
            let Some(parent_entity) = entities.find(parent) else {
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
            entities.new_uuid(),
            Name::new(name.to_string()),
            entities.next_order(),
        ));
        if let Some(parent_entity) = parent_entity {
            entity.insert(ChildOf(parent_entity));
        }
    }
}

fn reparent(
    mut reader: MessageReader<MoveFolderRequest>,
    entities: BookmarkEntities,
    folders: Query<(), With<Folder>>,
    mut commands: Commands,
) {
    let mut pending_parents = std::collections::HashMap::<Entity, Option<Entity>>::new();
    for request in reader.read() {
        let Some(folder_entity) = entities.find(&request.uuid) else {
            continue;
        };
        if folders.get(folder_entity).is_err() {
            continue;
        }
        if let Some(parent_uuid) = &request.parent {
            let Some(parent_entity) = entities.find(parent_uuid) else {
                continue;
            };
            if folders.get(parent_entity).is_ok()
                && entities.can_parent(folder_entity, parent_entity, &pending_parents)
            {
                pending_parents.insert(folder_entity, Some(parent_entity));
                commands
                    .entity(folder_entity)
                    .insert(ChildOf(parent_entity));
            }
        } else {
            pending_parents.insert(folder_entity, None);
            commands.entity(folder_entity).remove::<ChildOf>();
        }
    }
}

fn remove(
    mut reader: MessageReader<RemoveFolderRequest>,
    entities: BookmarkEntities,
    folders: Query<(&Uuid, &Name, Option<&BookmarkOrder>, Has<Collapsed>), With<Folder>>,
    children: Query<&Children>,
    mut undo: MessageWriter<RecordUndo<DeletedFolder>>,
    mut commands: Commands,
) {
    let mut removed = EntityHashSet::new();
    let mut to_remove = Vec::new();
    for request in reader.read() {
        if let Some(folder_entity) = entities.find(&request.uuid)
            && folders.get(folder_entity).is_ok()
            && removed.insert(folder_entity)
        {
            to_remove.push(folder_entity);
        }
    }
    for folder_entity in to_remove {
        let mut parent = entities.parent(folder_entity);
        while let Some(ancestor) = parent
            && removed.contains(&ancestor)
        {
            parent = entities.parent(ancestor);
        }
        let mut child_uuids = Vec::new();
        if let Ok(folder_children) = children.get(folder_entity) {
            for child in folder_children.iter() {
                if removed.contains(&child) {
                    continue;
                }
                if let Some(child_uuid) = entities.uuid(child) {
                    child_uuids.push(child_uuid);
                }
                if let Some(parent) = parent {
                    commands.entity(child).insert(ChildOf(parent));
                } else {
                    commands.entity(child).remove::<ChildOf>();
                }
            }
        }
        if let Ok((uuid, name, order, collapsed)) = folders.get(folder_entity) {
            let parent_uuid = parent.and_then(|ancestor| entities.uuid(ancestor));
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
    mut reader: MessageReader<RenameFolderRequest>,
    entities: BookmarkEntities,
    folders: Query<(), With<Folder>>,
    mut commands: Commands,
) {
    for request in reader.read() {
        let name = request.name.trim();
        if name.is_empty() {
            continue;
        }
        if let Some(folder_entity) = entities.find(&request.uuid)
            && folders.get(folder_entity).is_ok()
        {
            commands
                .entity(folder_entity)
                .insert(Name::new(name.to_string()));
        }
    }
}

fn toggle(
    mut reader: MessageReader<ToggleFolderRequest>,
    entities: BookmarkEntities,
    folders: Query<(), With<Folder>>,
    collapsed: Query<(), With<Collapsed>>,
    mut commands: Commands,
) {
    for request in reader.read() {
        if let Some(folder_entity) = entities.find(&request.uuid)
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
