use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::UiEvent;

use crate::event::RepositoryRequest;

use super::super::runtime::{GitTask, Runtime};
use super::super::state::{DirectoryStarted, GitRepositoryLoadRevision, GitState};
use super::{DirectoryListing, DirectoryLoad, GitDirectoryNavigation};

pub(super) struct DirectoryTasksPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum DirectoryTaskSet {
    Cleanup,
    Load,
    Preview,
}

impl Plugin for DirectoryTasksPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(load)
            .configure_sets(
                Update,
                (
                    DirectoryTaskSet::Cleanup,
                    DirectoryTaskSet::Load,
                    DirectoryTaskSet::Preview,
                )
                    .chain(),
            )
            .add_systems(Update, cleanup_inactive.in_set(DirectoryTaskSet::Cleanup))
            .add_systems(
                Update,
                (start_loads, poll_loads)
                    .chain()
                    .in_set(DirectoryTaskSet::Load),
            )
            .add_systems(
                Update,
                (start_previews, poll_previews)
                    .chain()
                    .in_set(DirectoryTaskSet::Preview),
            );
    }
}

#[derive(Component, Clone)]
struct PendingDirectoryLoad {
    revision: u64,
    path: PathBuf,
    came_from: String,
    show_hidden: bool,
}

#[derive(Component)]
struct DirectoryLoadTask {
    revision: u64,
    task: GitTask<DirectoryLoadOutput>,
}

struct DirectoryLoadOutput {
    listing: DirectoryListing,
    selected: usize,
    preview: Option<DirectoryListing>,
}

#[derive(Component, Clone)]
pub(super) struct PendingDirectoryPreview {
    pub(super) revision: u64,
    pub(super) path: PathBuf,
}

#[derive(Component)]
pub(super) struct DirectoryPreviewTask {
    revision: u64,
    task: GitTask<DirectoryListing>,
}

fn cleanup_inactive(
    inactive: Query<
        Entity,
        (
            Or<(
                With<PendingDirectoryLoad>,
                With<DirectoryLoadTask>,
                With<PendingDirectoryPreview>,
                With<DirectoryPreviewTask>,
            )>,
            Without<GitState>,
        ),
    >,
    mut commands: Commands,
) {
    for entity in &inactive {
        commands.entity(entity).remove::<(
            PendingDirectoryLoad,
            DirectoryLoadTask,
            PendingDirectoryPreview,
            DirectoryPreviewTask,
        )>();
    }
}

fn load(
    trigger: On<DirectoryLoad>,
    mut navigation: Query<&mut GitDirectoryNavigation>,
    mut states: Query<(&mut GitState, &mut GitRepositoryLoadRevision)>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok((mut state, mut load_revision)) = states.get_mut(entity) else {
        return;
    };
    let Ok(mut navigation) = navigation.get_mut(entity) else {
        return;
    };
    let path = PathBuf::from(&trigger.event().path);
    let _ = DirectoryStarted::from((&mut *state, &mut *load_revision, path.as_path()));
    navigation.load_revision = navigation.load_revision.wrapping_add(1).max(1);
    let revision = navigation.load_revision;
    let pending = PendingDirectoryLoad {
        revision,
        path,
        came_from: trigger.event().came_from.clone(),
        show_hidden: navigation.show_hidden,
    };
    commands
        .entity(entity)
        .remove::<(
            DirectoryLoadTask,
            PendingDirectoryPreview,
            DirectoryPreviewTask,
        )>()
        .insert(pending);
}

fn start_loads(
    pending: Query<(Entity, &PendingDirectoryLoad), Without<DirectoryLoadTask>>,
    runtime: Res<Runtime>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let wake = wake.as_deref().map(|wake| wake.0.clone());
    for (entity, pending) in &pending {
        let request = pending.clone();
        let revision = request.revision;
        let Some(task) = runtime
            .interactive
            .try_spawn(wake.clone(), move || {
                let listing = DirectoryListing::from(request.path.as_path());
                let entries: Vec<_> = listing
                    .entries
                    .iter()
                    .filter(|entry| request.show_hidden || !entry.name.starts_with('.'))
                    .collect();
                let selected = entries
                    .iter()
                    .position(|entry| entry.path == request.came_from)
                    .unwrap_or(0);
                let preview = entries
                    .get(selected)
                    .filter(|entry| entry.is_dir)
                    .map(|entry| DirectoryListing::from(Path::new(&entry.path)));
                DirectoryLoadOutput {
                    listing,
                    selected,
                    preview,
                }
            })
            .ok()
        else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<PendingDirectoryLoad>()
            .insert(DirectoryLoadTask { revision, task });
    }
}

fn poll_loads(
    mut tasks: Query<(Entity, &mut DirectoryLoadTask, &mut GitDirectoryNavigation)>,
    mut pages: Query<&mut vmux_ecs::PageMetadata>,
    mut states: Query<(&mut GitState, &mut GitRepositoryLoadRevision)>,
    routes: Query<&crate::RouteCodec>,
    mut commands: Commands,
) {
    let routes = routes.iter().next().copied().unwrap_or_default();
    for (entity, mut task, mut navigation) in &mut tasks {
        let Some(output) = task.task.poll() else {
            continue;
        };
        commands.entity(entity).remove::<DirectoryLoadTask>();
        let Ok(output) = output else {
            if let Ok((mut state, _)) = states.get_mut(entity) {
                state.snapshot.repository = None;
                state.snapshot.loading = false;
                state.snapshot.message.clear();
            }
            continue;
        };
        if navigation.load_revision != task.revision {
            continue;
        }
        let listing = output.listing;
        if let Ok((mut state, mut load_revision)) = states.get_mut(entity) {
            let _ =
                DirectoryStarted::from((&mut *state, &mut *load_revision, listing.path.as_path()));
        }
        navigation.selected = output.selected;
        navigation.preview = output.preview;
        if let Ok(mut page) = pages.get_mut(entity)
            && crate::RouteMatch::from((routes, page.url.as_str())).0
        {
            if let Some(url) = crate::BuiltRoute::from((routes, listing.path.as_path())).0 {
                page.url = url;
            }
            let name = listing
                .path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| "Git".to_string());
            page.title = format!("Git · {name}");
        }
        let repo_root = listing.repo_root.clone();
        navigation.current = Some(listing);
        let Some(repo_root) = repo_root else {
            if let Ok((mut state, _)) = states.get_mut(entity) {
                state.snapshot.repository = None;
                state.snapshot.loading = false;
                state.snapshot.message.clear();
            }
            continue;
        };
        let repo_root = repo_root.to_string_lossy().into_owned();
        commands.trigger(UiEvent {
            page: entity,
            payload: RepositoryRequest::from(repo_root),
        });
    }
}

fn start_previews(
    pending: Query<(Entity, &PendingDirectoryPreview), Without<DirectoryPreviewTask>>,
    runtime: Res<Runtime>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let wake = wake.as_deref().map(|wake| wake.0.clone());
    for (entity, pending) in &pending {
        let path = pending.path.clone();
        let revision = pending.revision;
        let Some(task) = runtime
            .interactive
            .try_spawn(wake.clone(), move || DirectoryListing::from(path.as_path()))
            .ok()
        else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<PendingDirectoryPreview>()
            .insert(DirectoryPreviewTask { revision, task });
    }
}

fn poll_previews(
    mut tasks: Query<(
        Entity,
        &mut DirectoryPreviewTask,
        &mut GitDirectoryNavigation,
    )>,
    mut commands: Commands,
) {
    for (entity, mut task, mut navigation) in &mut tasks {
        let Some(output) = task.task.poll() else {
            continue;
        };
        commands.entity(entity).remove::<DirectoryPreviewTask>();
        let Ok(preview) = output else {
            continue;
        };
        if navigation.preview_revision == task.revision {
            navigation.preview = Some(preview);
        }
    }
}
