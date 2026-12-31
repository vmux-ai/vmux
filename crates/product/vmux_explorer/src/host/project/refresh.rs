use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::layout::space::{Space, SpaceHierarchy};
use vmux_contract::workspace::{ProjectSessionActivity, ScopeProjectionRequest};
use vmux_ecs::{CollectionView, JobWake, PageMetadata, UiState, UiStateWrite};
use vmux_profile::{ProjectsRootError, ProjectsRootFilter, ProjectsRootQuery};
use vmux_project::contract::{ProjectCatalogView, ProjectDetailView, ProjectUiState, ProjectView};
use vmux_project::{
    ProjectChanged, ProjectId, ProjectRoute, RecordLookup, RegistrationData, RegistrationFilter,
};

use super::{Choices, ProjectCatalogTask, ProjectPageCatalog, ProjectPageRevision, ProjectPostSet};
use crate::host::project_store::{
    ProjectCanonicalIdFn, ProjectRegistrations, ProjectResolveFn, ProjectSaved, ProjectSnapshotFn,
};

pub(super) struct RefreshPlugin;

impl Plugin for RefreshPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            (sync_session_counts, saved, reload)
                .chain()
                .in_set(ProjectPostSet::Catalog),
        );
    }
}

fn sync_session_counts(
    sessions: Query<&ProjectSessionActivity>,
    changed: Query<(), Changed<ProjectSessionActivity>>,
    mut removed: RemovedComponents<ProjectSessionActivity>,
    pages: Query<(Entity, &PageMetadata, &UiState<ProjectUiState>)>,
    mut commands: Commands,
) {
    if changed.is_empty() && removed.read().next().is_none() {
        return;
    }
    for (entity, page, state) in &pages {
        if !<&str>::try_from(ProjectRoute(&page.url))
            .is_ok_and(|tail| tail.trim_end_matches('/').is_empty())
        {
            continue;
        }
        let Some(current) = state.retained.as_ref() else {
            continue;
        };
        let ProjectView::Catalog(view) = &current.view else {
            continue;
        };
        let updated = ProjectPageCatalog::from((
            ProjectPageCatalog {
                entries: view.entries.clone(),
                operation_pending: view.operation_pending,
            },
            sessions.iter(),
        ));
        let next = ProjectUiState {
            view: ProjectView::Catalog(ProjectCatalogView {
                entries: updated.entries,
                operation_pending: updated.operation_pending,
            }),
            collection_view: current.collection_view,
        };
        if next == *current {
            continue;
        }
        commands.trigger(UiStateWrite::<ProjectUiState>::from_event(entity, &next));
    }
}

fn saved(
    mut events: PopulatedMessageReader<ProjectSaved>,
    mut pages: Query<(
        Entity,
        &mut PageMetadata,
        &ProjectPageRevision,
        &ProjectId,
        Option<&Choices>,
        Has<ProjectCatalogTask>,
    )>,
    projects: Query<ProjectsRootQuery, ProjectsRootFilter>,
    registrations: Query<RegistrationData, RegistrationFilter>,
    hierarchy: SpaceHierarchy,
    collection_views: Query<&CollectionView, With<Space>>,
    mut commands: Commands,
) {
    let Ok(root) = projects
        .single()
        .map_err(ProjectsRootError::from)
        .and_then(|item| item.path())
    else {
        return;
    };
    let registrations = ProjectRegistrations(&registrations);
    let archived = ProjectSnapshotFn::from(registrations)(root).archived;
    for event in events.read() {
        if vmux_path::PathIdentity::resolve(root) != vmux_path::PathIdentity::resolve(&event.root) {
            continue;
        }
        for (entity, mut page, _, id, page_choices, has_pending) in &mut pages {
            if <&str>::try_from(ProjectRoute(&page.url)).is_err()
                || <&str>::try_from(ProjectRoute(&page.url))
                    .is_ok_and(|tail| tail.trim_end_matches('/').is_empty())
                || *id != event.id
                || ProjectCanonicalIdFn::from(registrations)(root, &page.url).as_ref() != Some(id)
            {
                continue;
            }
            page.title.clone_from(&event.name);
            commands.trigger(ScopeProjectionRequest {
                webview: entity,
                cwd: Some(event.directory.clone()),
            });
            let resolved_root = vmux_path::PathIdentity::resolve(root);
            let registered =
                RecordLookup::from((registrations.0, resolved_root.as_path(), id.0.as_str())).0;
            let path = match &registered {
                Some(record) => record.directory.clone(),
                None => match ProjectResolveFn::from(registrations)(&id.0, root) {
                    Some(Ok(path)) => path,
                    _ => continue,
                },
            };
            let mut choices = page_choices.map_or_else(Vec::new, |c| c.0.clone());
            for choice in &mut choices {
                choice.archived = archived.contains(&choice.url);
            }
            let name = registered.as_ref().map_or(&page.title, |r| &r.name).clone();
            let collection_view = hierarchy
                .get(entity)
                .and_then(|space| collection_views.get(space).ok())
                .copied()
                .unwrap_or_default();
            let state = ProjectUiState {
                view: ProjectView::Detail(ProjectDetailView {
                    id: id.clone(),
                    identity: id.0.clone(),
                    name,
                    path: path.to_string_lossy().into_owned(),
                    repository: registered.as_ref().and_then(|r| r.repository.clone()),
                    revision: registered.as_ref().map_or(0, |r| r.revision),
                    choices,
                    choices_pending: has_pending,
                }),
                collection_view,
            };
            commands.trigger(UiStateWrite::<ProjectUiState>::from_event(entity, &state));
        }
    }
}

fn reload(
    mut changed: PopulatedMessageReader<ProjectChanged>,
    projects: Query<ProjectsRootQuery, ProjectsRootFilter>,
    registrations: Query<RegistrationData, RegistrationFilter>,
    pages: Query<(Entity, &PageMetadata, &ProjectPageRevision)>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Ok(root) = projects
        .single()
        .map_err(ProjectsRootError::from)
        .and_then(|item| item.path())
    else {
        return;
    };
    if !changed.read().any(|change| change.root == root) {
        return;
    }
    let registrations = ProjectRegistrations(&registrations);
    let snapshot = ProjectSnapshotFn::from(registrations)(root);
    for (entity, page, revision) in &pages {
        if <&str>::try_from(ProjectRoute(&page.url)).is_err() {
            continue;
        }
        if !<&str>::try_from(ProjectRoute(&page.url))
            .is_ok_and(|tail| tail.trim_end_matches('/').is_empty())
            && ProjectCanonicalIdFn::from(registrations)(root, &page.url).is_none()
        {
            commands.entity(entity).remove::<ProjectCatalogTask>();
            commands.trigger(UiStateWrite::<ProjectUiState>::from_event(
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
