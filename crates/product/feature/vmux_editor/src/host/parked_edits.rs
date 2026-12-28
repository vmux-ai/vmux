use crate::edit::buffer::TextBuffer;
use crate::edit::document::Revision;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use bevy_ecs::system::Command;
use vmux_ecs::Order;
use vmux_git::DiffSource;

use super::editor::EditorBundle;
use super::fold_preferences::FileId;
use super::keymap::EditorKeymap;
use crate::platform::FileModifiedAt;

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct Parked;

pub(super) struct RestoreParkedBuffer {
    pub(super) owner: Entity,
    pub(super) entity: Entity,
    pub(super) keymap: EditorKeymap,
}

impl Command for RestoreParkedBuffer {
    type Out = ();

    fn apply(self, world: &mut World) {
        if world.get_entity(self.owner).is_err() {
            return;
        }
        let Ok(mut entry) = world.get_entity_mut(self.entity) else {
            return;
        };
        let Some((edit, diff)) = entry.take::<(EditorBundle, DiffSource)>() else {
            return;
        };
        entry.despawn();
        world
            .entity_mut(self.owner)
            .insert((edit, diff, self.keymap));
    }
}

pub(super) struct RestoreSavedParkedBuffer {
    pub(super) owner: Entity,
    pub(super) entity: Entity,
    pub(super) keymap: Entity,
}

impl Command for RestoreSavedParkedBuffer {
    type Out = ();

    fn apply(self, world: &mut World) {
        if world.get_entity(self.owner).is_err() || world.get_entity(self.entity).is_err() {
            return;
        }
        let Ok(mut source) = world.get_entity_mut(self.keymap) else {
            return;
        };
        let Some(keymap) = source.take::<EditorKeymap>() else {
            return;
        };
        RestoreParkedBuffer {
            owner: self.owner,
            entity: self.entity,
            keymap,
        }
        .apply(world);
    }
}

pub(super) struct RetainParkedBuffer {
    pub(super) owner: Entity,
    pub(super) incoming: Entity,
}

impl Command for RetainParkedBuffer {
    type Out = ();

    fn apply(self, world: &mut World) {
        if world.get_entity(self.owner).is_err() {
            return;
        }
        let (Some(buffer), Some(revision)) = (
            world.get::<TextBuffer>(self.incoming),
            world.get::<Revision>(self.incoming),
        ) else {
            return;
        };
        let path = buffer.path.clone();
        let dirty = revision.dirty;
        let content = world
            .get::<DiffSource>(self.incoming)
            .is_none()
            .then(|| buffer.rope.to_string());
        let modified = FileModifiedAt::from(path.as_path()).0;
        let children: Vec<Entity> = world
            .get::<Children>(self.owner)
            .map(|children| children.iter().collect())
            .unwrap_or_default();
        let (mut entries, mut existing) = (Vec::new(), None);
        for entity in children {
            if world.get::<Parked>(entity).is_none() {
                continue;
            }
            let (Some(file), Some(order), Some(rev)) = (
                world.get::<FileId>(entity),
                world.get::<Order>(entity),
                world.get::<Revision>(entity),
            ) else {
                continue;
            };
            if file.0 == path {
                existing = Some(entity);
            } else {
                entries.push((entity, order.0, rev.dirty));
            }
        }
        entries.sort_by_key(|(_, order, _)| *order);
        if let Some(existing) = existing {
            let _ = world.despawn(existing);
        }
        if let Ok(mut incoming) = world.get_entity_mut(self.incoming) {
            incoming.insert((
                Name::new("Parked editor"),
                FileId(path),
                ChildOf(self.owner),
                Order(entries.len() as u32),
                Modified(modified),
                Parked,
            ));
            if let Some(content) = content {
                incoming.insert(DiffSource { content, dirty });
            }
        }
        entries.push((self.incoming, entries.len() as u32, dirty));
        for (order, (entity, _, _)) in entries.iter().enumerate() {
            if let Ok(mut entry) = world.get_entity_mut(*entity) {
                entry.insert(Order(order as u32));
            }
        }
        while entries.len() > 8
            && let Some(index) = entries.iter().position(|(_, _, dirty)| !dirty)
        {
            let _ = world.despawn(entries.remove(index).0);
        }
    }
}

pub(super) struct TransferParkedBuffers {
    pub(super) source: Entity,
    pub(super) target: Entity,
}

impl Command for TransferParkedBuffers {
    type Out = ();

    fn apply(self, world: &mut World) {
        if self.source == self.target || world.get_entity(self.target).is_err() {
            return;
        }
        let target_children: Vec<Entity> = world
            .get::<Children>(self.target)
            .map(|children| children.iter().collect())
            .unwrap_or_default();
        for entity in target_children {
            if world.get::<Parked>(entity).is_some() {
                let _ = world.despawn(entity);
            }
        }
        let source_children: Vec<Entity> = world
            .get::<Children>(self.source)
            .map(|children| children.iter().collect())
            .unwrap_or_default();
        for entity in source_children {
            if world.get::<Parked>(entity).is_some()
                && let Ok(mut entry) = world.get_entity_mut(entity)
            {
                entry.insert(ChildOf(self.target));
            }
        }
    }
}

pub(super) struct ResumeParkedBuffer {
    pub(super) owner: Entity,
    pub(super) path: PathBuf,
    pub(super) keymap: EditorKeymap,
}

impl Command for ResumeParkedBuffer {
    type Out = ();

    fn apply(self, world: &mut World) {
        let children: Vec<Entity> = world
            .get::<Children>(self.owner)
            .map(|children| children.iter().collect())
            .unwrap_or_default();
        let mut selected = None;
        for entity in children {
            if world.get::<Parked>(entity).is_none() {
                continue;
            }
            let (Some(file), Some(revision), Some(modified)) = (
                world.get::<FileId>(entity),
                world.get::<Revision>(entity),
                world.get::<Modified>(entity),
            ) else {
                continue;
            };
            if file.0 == self.path {
                selected = Some((entity, revision.dirty, modified.0));
                break;
            }
        }
        let Some((entity, dirty, modified)) = selected else {
            return;
        };
        if !dirty && modified != FileModifiedAt::from(self.path.as_path()).0 {
            let _ = world.despawn(entity);
            return;
        }
        RestoreParkedBuffer {
            owner: self.owner,
            entity,
            keymap: self.keymap,
        }
        .apply(world);
    }
}

#[derive(QueryData)]
pub(super) struct ParkedBuffer {
    file: &'static FileId,
    revision: &'static Revision,
    modified: &'static Modified,
}

#[derive(Clone, Copy)]
pub(super) struct SelectedParkedBuffer(pub(super) Result<Option<Entity>, Entity>);

impl<'a>
    From<(
        Option<&'a Children>,
        &'a Path,
        &'a Query<'_, '_, ParkedBuffer, With<Parked>>,
    )> for SelectedParkedBuffer
{
    fn from(
        (children, path, buffers): (
            Option<&'a Children>,
            &'a Path,
            &'a Query<'_, '_, ParkedBuffer, With<Parked>>,
        ),
    ) -> Self {
        let mut selected = None;
        if let Some(children) = children {
            for entity in children.iter() {
                let Ok(row) = buffers.get(entity) else {
                    continue;
                };
                if row.file.0 == path {
                    selected = Some((entity, row.revision.dirty, row.modified.0));
                    break;
                }
            }
        }
        let Some((entity, dirty, modified)) = selected else {
            return Self(Ok(None));
        };
        if !dirty && modified != FileModifiedAt::from(path).0 {
            return Self(Err(entity));
        }
        Self(Ok(Some(entity)))
    }
}

pub(crate) struct RelocateBuffers {
    pub(crate) owner: Entity,
    pub(crate) old_path: PathBuf,
    pub(crate) new_path: PathBuf,
}

impl Command for RelocateBuffers {
    type Out = ();

    fn apply(self, world: &mut World) {
        if let Some(mut buffer) = world.get_mut::<TextBuffer>(self.owner)
            && let Ok(suffix) = buffer.path.strip_prefix(&self.old_path)
        {
            buffer.path = self.new_path.join(suffix);
        }
        let parked_children: Vec<Entity> = world
            .get::<Children>(self.owner)
            .map(|children| children.iter().collect())
            .unwrap_or_default();
        for child in parked_children {
            if world.get::<Parked>(child).is_none() {
                continue;
            }
            let relocated = world
                .get::<FileId>(child)
                .and_then(|file| file.0.strip_prefix(&self.old_path).ok())
                .map(|suffix| self.new_path.join(suffix));
            if let Some(next_path) = relocated {
                if let Some(mut file) = world.get_mut::<FileId>(child) {
                    file.0 = next_path.clone();
                }
                if let Some(mut buffer) = world.get_mut::<TextBuffer>(child) {
                    buffer.path = next_path;
                }
            }
        }
    }
}

pub(crate) struct EvictDeletedBuffers {
    pub(crate) owner: Entity,
    pub(crate) path: PathBuf,
}

impl Command for EvictDeletedBuffers {
    type Out = ();

    fn apply(self, world: &mut World) {
        let active_deleted = world
            .get::<TextBuffer>(self.owner)
            .is_some_and(|buffer| buffer.path.starts_with(&self.path));
        if active_deleted && let Ok(mut entity_mut) = world.get_entity_mut(self.owner) {
            entity_mut.remove::<(EditorBundle, DiffSource)>();
        }
        let parked_children: Vec<Entity> = world
            .get::<Children>(self.owner)
            .map(|children| children.iter().collect())
            .unwrap_or_default();
        for child in parked_children {
            let stale = world.get::<Parked>(child).is_some()
                && world
                    .get::<FileId>(child)
                    .is_some_and(|file| file.0.starts_with(&self.path));
            if stale {
                let _ = world.despawn(child);
            }
        }
    }
}

#[derive(Component)]
pub(super) struct Modified(Option<SystemTime>);
