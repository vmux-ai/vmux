use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::avatar::IdenticonSpec;
use vmux_contract::workspace::{ProjectSessionActivity, ScopeProjectionRequest};
use vmux_ecs::{JobWake, TaskPoll};
use vmux_project::contract::{ProjectUiState, ProjectView};
use vmux_project::{ProjectId, ProjectRoute};

use super::{
    Choices, Details, ProjectCatalogTask, ProjectPageCatalog, ProjectPageQueries,
    ProjectPageRevision, ProjectPostSet, ProjectUpdateSet,
};
use crate::host::project_store::{ProjectRegistrations, ProjectSaved};

pub(super) struct CatalogPlugin;

impl Plugin for CatalogPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (queue, sync_icons, finish_catalogs)
                .chain()
                .in_set(ProjectUpdateSet::Catalog),
        )
        .add_systems(
            PostUpdate,
            (sync_session_counts, saved, refresh)
                .chain()
                .in_set(ProjectPostSet::Catalog),
        );
    }
}

fn queue(
    mut queries: ProjectPageQueries,
    settings_q: Query<&vmux_contract::AppearanceState>,
    projects: Query<vmux_profile::ProjectsRootQuery, vmux_profile::ProjectsRootFilter>,
    registrations: vmux_project::Registrations,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let default_settings = vmux_contract::AppearanceState::default();
    let settings = settings_q.iter().next().unwrap_or(&default_settings);
    let mut ready = Vec::new();
    for (entity, mut page) in &mut queries.pages {
        let url = page.url.clone();
        let collection_view = queries
            .hierarchy
            .get(entity)
            .and_then(|space| queries.collection_views.get(space).ok())
            .copied()
            .unwrap_or_default();
        if !ProjectRoute(&url).is_page() {
            let Ok(mut revision) = queries.revisions.get_mut(entity) else {
                continue;
            };
            if revision.url == url {
                continue;
            }
            revision.url = url;
            revision.value = revision.value.wrapping_add(1).max(1);
            commands.entity(entity).remove::<ProjectCatalogTask>();
            commands.trigger(ScopeProjectionRequest {
                webview: entity,
                cwd: None,
            });
            continue;
        }
        if let Some(root) = projects.single().ok().and_then(|item| item.path().ok()) {
            match ProjectRegistrations(&registrations).ready(root) {
                Ok(false) => continue,
                Ok(true) => {}
                Err(error) => {
                    commands.trigger(vmux_ecs::UiStateWrite::<ProjectUiState>::from_event(
                        entity,
                        &ProjectUiState {
                            view: ProjectView::Error(error),
                            collection_view,
                        },
                    ));
                    continue;
                }
            }
        }
        let revision = match queries.revisions.get_mut(entity) {
            Ok(mut revision) => {
                if revision.url == url {
                    continue;
                }
                revision.url = url.clone();
                revision.value = revision.value.wrapping_add(1).max(1);
                revision.value
            }
            Err(_) => {
                commands
                    .entity(entity)
                    .insert(ProjectPageRevision::from(url.as_str()));
                1
            }
        };
        let root = match projects
            .single()
            .map_err(vmux_profile::ProjectsRootError::from)
            .and_then(|item| item.path())
        {
            Ok(root) => root.to_path_buf(),
            Err(error) => {
                commands.trigger(vmux_ecs::UiStateWrite::<ProjectUiState>::from_event(
                    entity,
                    &ProjectUiState {
                        view: ProjectView::Error(error.to_string()),
                        collection_view,
                    },
                ));
                continue;
            }
        };
        ready.push((entity, url, root, revision, collection_view));
        let _ = &mut page;
    }
    let registrations = ProjectRegistrations(&registrations);
    for (entity, url, root, revision, collection_view) in ready {
        let should_spawn = if ProjectRoute(&url).is_root() {
            queries.queue_root(entity, collection_view, &mut commands)
        } else {
            queries.queue_detail(entity, &url, &root, settings, registrations, &mut commands)
        };
        if should_spawn {
            let snapshot = registrations.snapshot(&root);
            commands.entity(entity).insert(ProjectCatalogTask::from((
                root,
                revision,
                wake.as_deref().map(|w| w.0.clone()),
                snapshot,
            )));
        }
    }
}

fn sync_icons(
    settings_q: Query<Ref<vmux_contract::AppearanceState>>,
    mut pages: Query<(
        Entity,
        &mut vmux_ecs::PageMetadata,
        &vmux_ecs::UiState<ProjectUiState>,
    )>,
    mut commands: Commands,
) {
    let Some(settings) = settings_q.iter().next() else {
        return;
    };
    if !settings.is_changed() {
        return;
    }
    for (entity, mut page, state) in &mut pages {
        if !ProjectRoute(&page.url).is_page() {
            continue;
        }
        let Some(current) = state.retained.as_ref() else {
            continue;
        };
        let next = current.clone().identified();
        if let ProjectView::Detail(detail) = &next.view {
            page.title.clone_from(&detail.name);
            let seed = if detail.identity.is_empty() {
                &detail.path
            } else {
                &detail.identity
            };
            page.icon = vmux_api::PageIcon::favicon(IdenticonSpec::favicon_with_variant(
                seed,
                settings.project_icon,
            ));
        }
        if next != *current {
            commands.trigger(vmux_ecs::UiStateWrite::<ProjectUiState>::from_event(
                entity, &next,
            ));
        }
    }
}

fn finish_catalogs(
    mut tasks: Query<(
        Entity,
        &mut ProjectCatalogTask,
        &vmux_ecs::PageMetadata,
        &ProjectPageRevision,
        Option<&ProjectId>,
        Option<&vmux_ecs::UiIpcEpoch>,
    )>,
    sessions: Query<&ProjectSessionActivity>,
    projects: Query<vmux_profile::ProjectsRootQuery, vmux_profile::ProjectsRootFilter>,
    registrations: vmux_project::Registrations,
    details: Details,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Ok(root) = projects
        .single()
        .map_err(vmux_profile::ProjectsRootError::from)
        .and_then(|item| item.path())
    else {
        return;
    };
    let registrations = ProjectRegistrations(&registrations);
    let archived = registrations.snapshot(root).archived;
    let poll = TaskPoll(wake.as_deref());
    for (entity, mut task, page, revision, id, epoch) in &mut tasks {
        if !ProjectRoute(&page.url).is_page() || revision.value != task.revision {
            commands.entity(entity).remove::<ProjectCatalogTask>();
            continue;
        }
        if epoch.is_some_and(|epoch| epoch.0 == 0) {
            continue;
        }
        if !ProjectRoute(&page.url).is_root() {
            let expected = registrations
                .canonical_id(root, &page.url)
                .unwrap_or_else(|| ProjectId(page.url.clone()));
            if id != Some(&expected) {
                continue;
            }
        }
        let Some(branches) = poll.poll(&mut task.task) else {
            continue;
        };
        commands.entity(entity).remove::<ProjectCatalogTask>();
        let state = Details::catalog(&registrations.snapshot(root), &branches);
        let mut state = if ProjectRoute(&page.url).is_root() {
            Details::with_session_counts(state, sessions.iter())
        } else {
            let Some(id) = id else {
                continue;
            };
            let choices = state.choices();
            let Some(projected) = details.snapshot(entity, id, page, Some(choices)) else {
                continue;
            };
            projected
        };
        match &mut state.view {
            ProjectView::Catalog(catalog) => {
                for entry in &mut catalog.entries {
                    entry.archived = archived.contains(&entry.url);
                }
            }
            ProjectView::Detail(detail) => {
                for entry in &mut detail.choices {
                    entry.archived = archived.contains(&entry.url);
                }
            }
            ProjectView::Loading | ProjectView::Error(_) => {}
        }
        state.collection_view = details
            .hierarchy
            .get(entity)
            .and_then(|space| details.collection_views.get(space).ok())
            .copied()
            .unwrap_or_default();
        let state = state.identified();
        if let ProjectView::Catalog(catalog) = &state.view {
            commands.entity(entity).insert(ProjectPageCatalog {
                entries: catalog.entries.clone(),
                operation_pending: catalog.operation_pending,
            });
        } else {
            commands.entity(entity).remove::<ProjectPageCatalog>();
        }
        commands.entity(entity).insert(Choices(state.choices()));
        commands.trigger(vmux_ecs::UiStateWrite::<ProjectUiState>::from_event(
            entity, &state,
        ));
    }
}

fn sync_session_counts(
    sessions: Query<&ProjectSessionActivity>,
    changed: Query<(), Changed<ProjectSessionActivity>>,
    mut removed: RemovedComponents<ProjectSessionActivity>,
    pages: Query<(
        Entity,
        &vmux_ecs::PageMetadata,
        &vmux_ecs::UiState<ProjectUiState>,
    )>,
    mut commands: Commands,
) {
    if changed.is_empty() && removed.read().next().is_none() {
        return;
    }
    for (entity, page, state) in &pages {
        if !ProjectRoute(&page.url).is_root() {
            continue;
        }
        let Some(current) = state.retained.as_ref() else {
            continue;
        };
        let next = Details::with_session_counts(current.clone(), sessions.iter());
        if next == *current {
            continue;
        }
        commands.trigger(vmux_ecs::UiStateWrite::<ProjectUiState>::from_event(
            entity, &next,
        ));
    }
}

fn saved(
    mut events: PopulatedMessageReader<ProjectSaved>,
    mut pages: Query<(
        Entity,
        &mut vmux_ecs::PageMetadata,
        &ProjectPageRevision,
        &ProjectId,
    )>,
    details: Details,
    mut commands: Commands,
) {
    let Ok(root) = details
        .projects
        .single()
        .map_err(vmux_profile::ProjectsRootError::from)
        .and_then(|item| item.path())
    else {
        return;
    };
    for event in events.read() {
        if vmux_path::PathIdentity::resolve(root) != vmux_path::PathIdentity::resolve(&event.root) {
            continue;
        }
        for (entity, mut page, _, id) in &mut pages {
            if !ProjectRoute(&page.url).is_page()
                || ProjectRoute(&page.url).is_root()
                || *id != event.id
                || ProjectRegistrations(&details.registrations)
                    .canonical_id(root, &page.url)
                    .as_ref()
                    != Some(id)
            {
                continue;
            }
            page.title.clone_from(&event.name);
            commands.trigger(ScopeProjectionRequest {
                webview: entity,
                cwd: Some(event.directory.clone()),
            });
            if let Some(state) = details.snapshot(entity, id, &page, None) {
                commands.trigger(vmux_ecs::UiStateWrite::<ProjectUiState>::from_event(
                    entity, &state,
                ));
            }
        }
    }
}

fn refresh(
    mut changed: PopulatedMessageReader<vmux_project::ProjectChanged>,
    projects: Query<vmux_profile::ProjectsRootQuery, vmux_profile::ProjectsRootFilter>,
    registrations: vmux_project::Registrations,
    pages: Query<(Entity, &vmux_ecs::PageMetadata, &ProjectPageRevision)>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Ok(root) = projects
        .single()
        .map_err(vmux_profile::ProjectsRootError::from)
        .and_then(|item| item.path())
    else {
        return;
    };
    if !changed.read().any(|change| change.root == root) {
        return;
    }
    let registrations = ProjectRegistrations(&registrations);
    let snapshot = registrations.snapshot(root);
    for (entity, page, revision) in &pages {
        if !ProjectRoute(&page.url).is_page() {
            continue;
        }
        if !ProjectRoute(&page.url).is_root()
            && registrations.canonical_id(root, &page.url).is_none()
        {
            commands.entity(entity).remove::<ProjectCatalogTask>();
            commands.trigger(vmux_ecs::UiStateWrite::<ProjectUiState>::from_event(
                entity,
                &ProjectUiState {
                    view: ProjectView::Error(vmux_i18n::translate("error-page-not-found")),
                    ..Default::default()
                },
            ));
            continue;
        }
        let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
        commands.entity(entity).insert(ProjectCatalogTask::from((
            root.to_path_buf(),
            revision.value,
            wake,
            snapshot.clone(),
        )));
    }
}
