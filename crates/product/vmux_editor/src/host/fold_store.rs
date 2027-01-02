use crate::host::editor::{Edit, EditReadOnly};
use std::collections::BTreeSet;
use std::path::PathBuf;

use crate::host::fold_filesystem::{FileWake, FilesystemPlugin};
use crate::host::fold_preferences::{
    Collapsed, FileId, FoldPlugin, FoldSet, Loaded, Mutation, Record, RetryRequest, Root, Scope,
    State, Ticket, UpdateRequest,
};
use bevy_app::prelude::*;
use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::Commands;
use bevy_ecs::prelude::*;
use vmux_ecs::{Dirty, JobWake, Revision};
use vmux_profile::{ActiveProfile, ProfileDirectories, StateDirectory};

use super::editor::FileView;
use super::file_lifecycle::EditorFileLoadedSet;
use super::fold::{FoldReconciled, FoldState};
use super::viewport::{CursorRenderRequest, ViewportRenderRequest};
use crate::edit::buffer::TextBuffer;

pub(super) struct FoldStorePlugin;

impl Plugin for FoldStorePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((FoldPlugin, FilesystemPlugin))
            .add_systems(Update, (bind, forward).chain().before(FoldSet::Restore))
            .add_systems(
                Update,
                attach
                    .after(EditorFileLoadedSet)
                    .after(FoldSet::Restore)
                    .before(FoldSet::Mutate),
            )
            .add_systems(Update, (project, report).in_set(FoldSet::Project));
    }
}

#[derive(Component)]
struct Binding {
    ticket: Ticket,
    path: PathBuf,
    revision: Option<Revision>,
    projected: BTreeSet<u32>,
    initialized: bool,
}

fn bind(
    profiles: Query<(Entity, &ProfileDirectories, Option<&Root>), With<ActiveProfile>>,
    job_wake: Option<Res<JobWake>>,
    wake: Option<Res<FileWake>>,
    mut commands: Commands,
) {
    for (entity, directories, root) in &profiles {
        let path = PathBuf::from(StateDirectory(&directories.0)).join("folds.ron");
        if root.is_none_or(|root| root.0 != path) {
            commands.entity(entity).insert(Root(path));
        }
    }
    if wake.is_none()
        && let Some(job_wake) = job_wake
    {
        commands.insert_resource(FileWake(job_wake.0.clone()));
    }
}

fn attach(
    If(root): If<Single<(&Root, &Scope), With<ActiveProfile>>>,
    views: Populated<(Entity, &FileView, Ref<TextBuffer>, Option<&Binding>)>,
    mut commands: Commands,
) {
    let (path, scope) = root.into_inner();
    if path.0 != scope.0.path {
        return;
    }
    let ticket = &scope.0;
    for (entity, file, buffer, binding) in &views {
        let path = PathBuf::from(vmux_path::PathIdentity::from(&file.path));
        if !buffer.is_added()
            && binding.is_some_and(|binding| binding.ticket == *ticket && binding.path == path)
        {
            continue;
        }
        if binding.is_some() {
            commands.entity(entity).remove::<Dirty<FoldState>>();
        }
        commands.entity(entity).insert(Binding {
            ticket: ticket.clone(),
            path,
            revision: None,
            projected: BTreeSet::new(),
            initialized: false,
        });
    }
}

fn forward(
    views: Populated<(Entity, &FileView, EditReadOnly, &Binding), With<Dirty<FoldState>>>,
    roots: Query<(&Root, &Scope, Option<&Loaded>, &State)>,
    mut updates: MessageWriter<UpdateRequest>,
    mut retries: MessageWriter<RetryRequest>,
    mut commands: Commands,
) {
    for (entity, file, editor, binding) in &views {
        let Ok((root_path, scope, loaded, state)) = roots.get(binding.ticket.owner) else {
            continue;
        };
        if root_path.0 != binding.ticket.path
            || scope.0 != binding.ticket
            || loaded.is_none()
            || vmux_path::PathIdentity::from(&file.path).as_path() != binding.path
        {
            continue;
        }
        let current: BTreeSet<_> = editor.folds.collapsed.iter().copied().collect();
        let collapse = current.difference(&binding.projected).copied().collect();
        let mut expand = BTreeSet::new();
        for line in binding.projected.difference(&current) {
            if editor
                .folds
                .regions
                .iter()
                .any(|region| region.start == *line)
            {
                expand.insert(*line);
            }
        }
        updates.write(UpdateRequest {
            ticket: binding.ticket.clone(),
            file: FileId(binding.path.clone()),
            mutation: Mutation { collapse, expand },
        });
        if state.error.is_some() {
            retries.write(RetryRequest(binding.ticket.clone()));
        }
        commands.entity(entity).remove::<Dirty<FoldState>>();
    }
}

fn project(
    roots: Query<(&Root, &Scope, Option<&Loaded>)>,
    records: Query<(&FileId, &Collapsed, &Revision, &ChildOf), With<Record>>,
    mut views: Populated<(Entity, &FileView, Edit, &mut Binding, Has<Dirty<FoldState>>)>,
    mut commands: Commands,
) {
    for (entity, file, mut editor, mut binding, dirty) in &mut views {
        let ready = roots
            .get(binding.ticket.owner)
            .is_ok_and(|(path, scope, loaded)| {
                path.0 == binding.ticket.path && scope.0 == binding.ticket && loaded.is_some()
            });
        if !ready || vmux_path::PathIdentity::from(&file.path).as_path() != binding.path {
            continue;
        }
        let mut record = None;
        for (id, collapsed, revision, parent) in &records {
            if parent.parent() == binding.ticket.owner && id.0 == binding.path {
                if record.is_some() {
                    record = None;
                    break;
                }
                record = Some((collapsed, revision));
            }
        }
        let revision = record.map(|(_, revision)| *revision);
        let editor_changed = editor.core.buffer.is_changed()
            || editor.core.carets.is_changed()
            || editor.folds.is_changed()
            || editor.cache.is_changed();
        if binding.initialized && binding.revision == revision && !editor_changed {
            continue;
        }
        if dirty {
            continue;
        }
        let mut projected = BTreeSet::new();
        if let Some((collapsed, _)) = record {
            for region in &editor.folds.regions {
                if collapsed.0.contains(&region.start) {
                    projected.insert(region.start);
                }
            }
        }
        if binding.initialized
            && binding.revision == revision
            && binding.projected == projected
            && editor
                .folds
                .collapsed
                .iter()
                .copied()
                .collect::<BTreeSet<_>>()
                == projected
        {
            continue;
        }
        editor.folds.collapsed = projected.iter().copied().collect();
        let _ = FoldReconciled::from(&mut *editor.folds);
        let () = From::from(&mut editor);
        binding.projected = projected;
        binding.revision = revision;
        binding.initialized = true;
        commands.trigger(ViewportRenderRequest::from(entity));
        commands.trigger(CursorRenderRequest::from(entity));
    }
}

fn report(roots: Populated<(&Root, &State), Changed<State>>) {
    for (root, state) in &roots {
        if let Some(error) = state.error.as_deref() {
            tracing::warn!(path = %root.0.display(), "fold store failed: {error}");
        }
    }
}

#[cfg(test)]
mod tests;
