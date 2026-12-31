use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::avatar::IdenticonSpec;
use vmux_api::{BuiltinIcon, PageIcon};
use vmux_contract::AppearanceState;
use vmux_contract::layout::space::{Space, SpaceHierarchy};
use vmux_contract::workspace::{ProjectSessionActivity, ScopeProjectionRequest};
use vmux_ecs::page::PrewarmedPage;
use vmux_ecs::{
    CollectionView, JobWake, PageMetadata, TaskPoll, UiIpcEpoch, UiState, UiStateWrite,
};
use vmux_profile::{ProjectsRootError, ProjectsRootFilter, ProjectsRootQuery};
use vmux_project::contract::{ProjectDetailView, ProjectUiState, ProjectView};
use vmux_project::{
    ProjectId, ProjectRoute, RecordLookup, RegistrationData, RegistrationFilter, RootReady,
};

use super::{
    Choices, ProjectCatalogTask, ProjectPageCatalog, ProjectPageRevision, ProjectUpdateSet,
};
use crate::host::project_store::{
    ProjectCanonicalIdFn, ProjectDetailViewFn, ProjectErrorFormatter, ProjectRegistrations,
    ProjectResolveFn, ProjectSnapshotFn, ProjectStorePlugin,
};

pub(super) struct CatalogPlugin;

impl Plugin for CatalogPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                queue.pipe(apply_queued_pages),
                sync_icons,
                finish_catalogs.pipe(publish_finished),
            )
                .chain()
                .in_set(ProjectUpdateSet::Catalog),
        );
    }
}

fn queue(
    mut pages: Query<
        (Entity, &PageMetadata, Option<&mut ProjectPageRevision>),
        (
            Or<(Changed<PageMetadata>, Without<ProjectPageRevision>)>,
            Without<PrewarmedPage>,
        ),
    >,
    hierarchy: SpaceHierarchy,
    collection_views: Query<&CollectionView, With<Space>>,
    projects: Query<ProjectsRootQuery, ProjectsRootFilter>,
    registrations: Query<RegistrationData, RegistrationFilter>,
    mut commands: Commands,
) -> Vec<(Entity, String, PathBuf, u64, CollectionView)> {
    let mut ready = Vec::new();
    for (entity, page, revision) in &mut pages {
        let url = page.url.clone();
        let collection_view = hierarchy
            .get(entity)
            .and_then(|space| collection_views.get(space).ok())
            .copied()
            .unwrap_or_default();
        if <&str>::try_from(ProjectRoute(&url)).is_err() {
            let Some(mut revision) = revision else {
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
            let resolved_root = vmux_path::PathIdentity::resolve(root);
            match RootReady::try_from((&registrations, resolved_root.as_path()))
                .map(|ready| ready.0)
                .map_err(ProjectErrorFormatter::from(ProjectStorePlugin))
            {
                Ok(false) => continue,
                Ok(true) => {}
                Err(error) => {
                    commands.trigger(UiStateWrite::<ProjectUiState>::from_event(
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
        let revision = match revision {
            Some(mut revision) => {
                if revision.url == url {
                    continue;
                }
                revision.url = url.clone();
                revision.value = revision.value.wrapping_add(1).max(1);
                revision.value
            }
            None => {
                commands
                    .entity(entity)
                    .insert(ProjectPageRevision::from(url.as_str()));
                1
            }
        };
        let root = match projects
            .single()
            .map_err(ProjectsRootError::from)
            .and_then(|item| item.path())
        {
            Ok(root) => root.to_path_buf(),
            Err(error) => {
                commands.trigger(UiStateWrite::<ProjectUiState>::from_event(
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
    }
    ready
}

fn apply_queued_pages(
    In(ready): In<Vec<(Entity, String, PathBuf, u64, CollectionView)>>,
    mut pages: Query<(&mut PageMetadata, Option<&Choices>, Has<ProjectPageCatalog>)>,
    settings_q: Query<&AppearanceState>,
    registrations: Query<RegistrationData, RegistrationFilter>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let default_settings = AppearanceState::default();
    let settings = settings_q.iter().next().unwrap_or(&default_settings);
    let registrations = ProjectRegistrations(&registrations);
    for (entity, url, root, revision, collection_view) in ready {
        let Ok((mut page, page_choices, has_catalog)) = pages.get_mut(entity) else {
            continue;
        };
        let should_spawn = if <&str>::try_from(ProjectRoute(&url))
            .is_ok_and(|tail| tail.trim_end_matches('/').is_empty())
        {
            page.title = vmux_i18n::translate("layout-projects");
            page.icon = PageIcon::Builtin(BuiltinIcon::Project);
            commands.trigger(ScopeProjectionRequest {
                webview: entity,
                cwd: None,
            });
            if !has_catalog {
                commands.trigger(UiStateWrite::<ProjectUiState>::from_event(
                    entity,
                    &ProjectUiState {
                        view: ProjectView::Loading,
                        collection_view,
                    },
                ));
            }
            true
        } else {
            let choices = page_choices.map_or_else(Vec::new, |c| c.0.clone());
            let (state, cwd) = match ProjectDetailViewFn::from(registrations)(&url, &root, choices)
            {
                Some(Ok((detail, path))) => {
                    commands.entity(entity).insert(detail.id.clone());
                    (
                        ProjectUiState {
                            view: ProjectView::Detail(detail),
                            collection_view,
                        },
                        Some(path),
                    )
                }
                Some(Err(error)) => (
                    ProjectUiState {
                        view: ProjectView::Error(error),
                        collection_view,
                    },
                    None,
                ),
                None => continue,
            };
            let mut state = state;
            let seed = if let ProjectView::Detail(detail) = &mut state.view {
                detail.identity = detail.id.0.clone();
                for entry in &mut detail.choices {
                    entry.identity = entry.id.0.clone();
                }
                page.title.clone_from(&detail.name);
                if detail.identity.is_empty() {
                    detail.path.clone()
                } else {
                    detail.identity.clone()
                }
            } else {
                commands.entity(entity).remove::<ProjectId>();
                url.clone()
            };
            commands
                .entity(entity)
                .remove::<(ProjectPageCatalog, ProjectCatalogTask)>()
                .insert(Choices::from(&state));
            page.icon = PageIcon::from(String::from(&IdenticonSpec::from((
                seed.as_str(),
                settings.project_icon,
            ))));
            commands.trigger(ScopeProjectionRequest {
                webview: entity,
                cwd,
            });
            commands.trigger(UiStateWrite::<ProjectUiState>::from_event(entity, &state));
            matches!(state.view, ProjectView::Detail(_))
        };
        if should_spawn {
            let snapshot = ProjectSnapshotFn::from(registrations)(&root);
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
    settings_q: Query<Ref<AppearanceState>>,
    mut pages: Query<(Entity, &mut PageMetadata, &UiState<ProjectUiState>)>,
    mut commands: Commands,
) {
    let Some(settings) = settings_q.iter().next() else {
        return;
    };
    if !settings.is_changed() {
        return;
    }
    for (entity, mut page, state) in &mut pages {
        if <&str>::try_from(ProjectRoute(&page.url)).is_err() {
            continue;
        }
        let Some(current) = state.retained.as_ref() else {
            continue;
        };
        let mut next = current.clone();
        match &mut next.view {
            ProjectView::Catalog(catalog) => {
                for entry in &mut catalog.entries {
                    entry.identity = entry.id.0.clone();
                }
            }
            ProjectView::Detail(detail) => {
                detail.identity = detail.id.0.clone();
                for entry in &mut detail.choices {
                    entry.identity = entry.id.0.clone();
                }
            }
            ProjectView::Loading | ProjectView::Error(_) => {}
        }
        if let ProjectView::Detail(detail) = &next.view {
            page.title.clone_from(&detail.name);
            let seed = if detail.identity.is_empty() {
                &detail.path
            } else {
                &detail.identity
            };
            page.icon = PageIcon::from(String::from(&IdenticonSpec::from((
                seed.as_str(),
                settings.project_icon,
            ))));
        }
        if next != *current {
            commands.trigger(UiStateWrite::<ProjectUiState>::from_event(entity, &next));
        }
    }
}

fn finish_catalogs(
    mut tasks: Query<(
        Entity,
        &mut ProjectCatalogTask,
        &PageMetadata,
        &ProjectPageRevision,
        Option<&ProjectId>,
        Option<&UiIpcEpoch>,
    )>,
    sessions: Query<&ProjectSessionActivity>,
    projects: Query<ProjectsRootQuery, ProjectsRootFilter>,
    registrations: Query<RegistrationData, RegistrationFilter>,
    hierarchy: SpaceHierarchy,
    collection_views: Query<&CollectionView, With<Space>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) -> Vec<(Entity, ProjectUiState)> {
    let Ok(root) = projects
        .single()
        .map_err(ProjectsRootError::from)
        .and_then(|item| item.path())
    else {
        return Vec::new();
    };
    let registrations = ProjectRegistrations(&registrations);
    let snapshot = ProjectSnapshotFn::from(registrations)(root);
    let poll = TaskPoll(wake.as_deref());
    let mut finished = Vec::new();
    for (entity, mut task, page, revision, id, epoch) in &mut tasks {
        if <&str>::try_from(ProjectRoute(&page.url)).is_err() || revision.value != task.revision {
            commands.entity(entity).remove::<ProjectCatalogTask>();
            continue;
        }
        if epoch.is_some_and(|epoch| epoch.0 == 0) {
            continue;
        }
        if !<&str>::try_from(ProjectRoute(&page.url))
            .is_ok_and(|tail| tail.trim_end_matches('/').is_empty())
        {
            let expected = ProjectCanonicalIdFn::from(registrations)(root, &page.url)
                .unwrap_or_else(|| ProjectId(page.url.clone()));
            if id != Some(&expected) {
                continue;
            }
        }
        let Some(branches) = poll.poll(&mut task.task) else {
            continue;
        };
        commands.entity(entity).remove::<ProjectCatalogTask>();
        let catalog = ProjectPageCatalog::from((&snapshot, &branches));
        let collection_view = hierarchy
            .get(entity)
            .and_then(|space| collection_views.get(space).ok())
            .copied()
            .unwrap_or_default();
        let mut state = if <&str>::try_from(ProjectRoute(&page.url))
            .is_ok_and(|tail| tail.trim_end_matches('/').is_empty())
        {
            let mut state =
                ProjectUiState::from(ProjectPageCatalog::from((catalog, sessions.iter())));
            state.collection_view = collection_view;
            state
        } else {
            let Some(id) = id else {
                continue;
            };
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
            let mut choices = catalog.entries;
            for choice in &mut choices {
                choice.archived = snapshot.archived.contains(&choice.url);
            }
            let name = registered.as_ref().map_or(&page.title, |r| &r.name).clone();
            ProjectUiState {
                view: ProjectView::Detail(ProjectDetailView {
                    id: id.clone(),
                    identity: id.0.clone(),
                    name,
                    path: path.to_string_lossy().into_owned(),
                    repository: registered.as_ref().and_then(|r| r.repository.clone()),
                    revision: registered.as_ref().map_or(0, |r| r.revision),
                    choices,
                    choices_pending: false,
                }),
                collection_view,
            }
        };
        if let ProjectView::Catalog(catalog) = &mut state.view {
            for entry in &mut catalog.entries {
                entry.archived = snapshot.archived.contains(&entry.url);
            }
        }
        finished.push((entity, state));
    }
    finished
}

fn publish_finished(In(finished): In<Vec<(Entity, ProjectUiState)>>, mut commands: Commands) {
    for (entity, mut state) in finished {
        match &mut state.view {
            ProjectView::Catalog(catalog) => {
                for entry in &mut catalog.entries {
                    entry.identity = entry.id.0.clone();
                }
            }
            ProjectView::Detail(detail) => {
                detail.identity = detail.id.0.clone();
                for entry in &mut detail.choices {
                    entry.identity = entry.id.0.clone();
                }
            }
            ProjectView::Loading | ProjectView::Error(_) => {}
        }
        if let ProjectView::Catalog(catalog) = &state.view {
            commands.entity(entity).insert(ProjectPageCatalog {
                entries: catalog.entries.clone(),
                operation_pending: catalog.operation_pending,
            });
        } else {
            commands.entity(entity).remove::<ProjectPageCatalog>();
        }
        commands.entity(entity).insert(Choices::from(&state));
        commands.trigger(UiStateWrite::<ProjectUiState>::from_event(entity, &state));
    }
}
