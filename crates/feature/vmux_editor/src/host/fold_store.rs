use crate::host::editor::{Edit, EditReadOnly};
use std::path::PathBuf;
use std::sync::Arc;
use std::task::Wake;

use crate::driver::fold::{FileWake, FilesystemPlugin};
use crate::host::fold_preferences::{
    Collapsed, FileId, FoldPlugin, FoldSet, Mutation, Preferences, RetryRequest, Root, State,
    Ticket, UpdateRequest,
};
use bevy::prelude::*;
use bevy::prelude::{App, Commands, Plugin};
use bevy::winit::EventLoopProxyWrapper;
use vmux_ecs::Revision;
use vmux_ecs::profile::{ActiveProfile, ProfileDirectories};

use super::editor::FileView;
use super::file_lifecycle::EditorFileLoadedSet;
use super::viewport::{CursorRenderRequest, FoldsDirty, ViewportRenderRequest};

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
    #[allow(unknown_lints, vmux_ecs_ownership)]
    projected: Collapsed,
    initialized: bool,
}

#[allow(unknown_lints, vmux_ecs_ownership)]
struct EventLoopWake(vmux_runner::WinitWake);

impl Wake for EventLoopWake {
    fn wake(self: Arc<Self>) {
        self.0.now();
    }
}

fn bind(
    profiles: Query<(Entity, &ProfileDirectories, Option<&Root>), With<ActiveProfile>>,
    proxy: Option<Res<EventLoopProxyWrapper>>,
    wake: Option<Res<FileWake>>,
    mut commands: Commands,
) {
    for (entity, directories, root) in &profiles {
        let path = directories.0.profile().join("folds.ron");
        if root.is_none_or(|root| root.0 != path) {
            commands.entity(entity).insert(Root(path));
        }
    }
    if wake.is_none()
        && let Some(proxy) = proxy
    {
        let wake = EventLoopWake(vmux_runner::WinitWake::beside(Some(&proxy)));
        commands.insert_resource(FileWake(Arc::new(wake).into()));
    }
}

fn attach(
    roots: Query<Entity, (With<Root>, With<ActiveProfile>)>,
    preferences: Preferences,
    views: Query<(
        Entity,
        &FileView,
        Ref<crate::edit::buffer::TextBuffer>,
        Option<&Binding>,
    )>,
    mut commands: Commands,
) {
    let Ok(root) = roots.single() else {
        return;
    };
    let Some(ticket) = preferences.ticket(root) else {
        return;
    };
    for (entity, file, buffer, binding) in &views {
        let path = vmux_path::PathIdentity::resolve(&file.path).into_path_buf();
        if !buffer.is_added()
            && binding.is_some_and(|binding| binding.ticket == *ticket && binding.path == path)
        {
            continue;
        }
        if binding.is_some() {
            commands.entity(entity).remove::<FoldsDirty>();
        }
        commands.entity(entity).insert(Binding {
            ticket: ticket.clone(),
            path,
            revision: None,
            projected: Collapsed::default(),
            initialized: false,
        });
    }
}

fn forward(
    views: Query<(Entity, &FileView, EditReadOnly, &Binding), With<FoldsDirty>>,
    preferences: Preferences,
    roots: Query<&State, With<Root>>,
    mut updates: MessageWriter<UpdateRequest>,
    mut retries: MessageWriter<RetryRequest>,
    mut commands: Commands,
) {
    for (entity, file, editor, binding) in &views {
        if !preferences.ready(&binding.ticket)
            || vmux_path::PathIdentity::resolve(&file.path).as_path() != binding.path
        {
            continue;
        }
        let current: std::collections::BTreeSet<_> =
            editor.folds.collapsed.iter().copied().collect();
        let collapse = current.difference(&binding.projected.0).copied().collect();
        let mut expand = std::collections::BTreeSet::new();
        for line in binding.projected.0.difference(&current) {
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
        if roots
            .get(binding.ticket.owner)
            .is_ok_and(|state| state.error().is_some())
        {
            retries.write(RetryRequest(binding.ticket.clone()));
        }
        commands.entity(entity).remove::<FoldsDirty>();
    }
}

fn project(
    preferences: Preferences,
    mut views: Query<(Entity, &FileView, Edit, &mut Binding, Has<FoldsDirty>)>,
    mut commands: Commands,
) {
    for (entity, file, mut editor, mut binding, dirty) in &mut views {
        if !preferences.ready(&binding.ticket)
            || vmux_path::PathIdentity::resolve(&file.path).as_path() != binding.path
        {
            continue;
        }
        let record = preferences.get(&binding.ticket, &binding.path);
        let revision = record.map(|(_, _, revision)| *revision);
        if binding.initialized && binding.revision == revision && !editor.is_changed() {
            continue;
        }
        if dirty {
            continue;
        }
        let mut projected = Collapsed::default();
        if let Some((_, collapsed, _)) = record {
            for region in &editor.folds.regions {
                if collapsed.0.contains(&region.start) {
                    projected.0.insert(region.start);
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
                .collect::<std::collections::BTreeSet<_>>()
                == projected.0
        {
            continue;
        }
        editor.folds.collapsed = projected.0.iter().copied().collect();
        editor.folds.reconcile();
        editor.sync_fold_view();
        binding.projected = projected;
        binding.revision = revision;
        binding.initialized = true;
        commands.trigger(ViewportRenderRequest::new(entity));
        commands.trigger(CursorRenderRequest::new(entity));
    }
}

fn report(roots: Query<(&Root, &State), Changed<State>>) {
    for (root, state) in &roots {
        if let Some(error) = state.error() {
            tracing::warn!(path = %root.0.display(), "fold store failed: {error}");
        }
    }
}

#[cfg(test)]
mod tests;
