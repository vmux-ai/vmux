use std::path::{Path, PathBuf};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::open_target::OpenTarget;
use vmux_contract::layout::space::{FocusedSpace, Space, SpaceHierarchy};
use vmux_contract::layout::stack::ActiveTabParam;
use vmux_contract::layout::tab::Context as TabContext;
use vmux_contract::workspace::ProjectContextOpenRequest;
use vmux_contract::{NewTabRequest, OpenPolicy, OpenRequest};
use vmux_ecs::{CollectionView, PageMetadata, UiEvent, UiStateWrite};
use vmux_git::{RepoInfoCache, RepoInfoCached};
use vmux_profile::{ProjectsRootError, ProjectsRootFilter, ProjectsRootQuery};
use vmux_project::contract::{
    ProjectCatalogView, ProjectCollectionViewRequest, ProjectDetailView, ProjectUiState,
    ProjectView,
};
use vmux_project::{ProjectId, RecordLookup, RegistrationData, RegistrationFilter, UrlLookup};

use super::{Choices, ProjectCatalogTask, ProjectPageCatalog};
use crate::host::project_store::{ProjectRegistrations, ProjectResolveFn, ProjectSnapshotFn};

pub(super) struct ContextPlugin;

impl Plugin for ContextPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(open).add_observer(collection_view);
    }
}

fn open(
    request: On<ProjectContextOpenRequest>,
    mut info: Query<&mut RepoInfoCache>,
    projects: Query<ProjectsRootQuery, ProjectsRootFilter>,
    registrations: Query<RegistrationData, RegistrationFilter>,
    active: ActiveTabParam,
    workspace: TabContext,
    space: FocusedSpace,
    mut writers: ParamSet<(MessageWriter<OpenRequest>, MessageWriter<NewTabRequest>)>,
) {
    let mut directory = space.startup_dir().map(PathBuf::from);
    let mut project = None;
    if let Some(tab) = active.get() {
        directory = workspace.directory(tab).or(directory);
        project = workspace.project_directory(tab);
    }
    if project.is_none()
        && let Some(directory) = directory.as_ref()
        && let Ok(mut repository_info) = info.single_mut()
        && let Some(repository) =
            RepoInfoCached::from((&mut repository_info.store, directory.as_path())).0
    {
        project = Some(<&Path>::from(&repository).to_path_buf());
    }
    let selected = project
        .as_ref()
        .or(directory.as_ref())
        .map(|directory| PathBuf::from(vmux_path::PathIdentity::resolve(directory)));
    let mut url = crate::PROJECTS_ROOT.to_string();
    if let (Ok(root), Some(directory)) = (
        projects
            .single()
            .map_err(ProjectsRootError::from)
            .and_then(|item| item.path()),
        selected.as_deref(),
    ) && let Some(current) = UrlLookup::from((
        &registrations,
        vmux_path::PathIdentity::resolve(root).as_path(),
        vmux_path::PathIdentity::resolve(directory).as_path(),
    ))
    .0
    {
        url = current;
    }
    if request.open == Some(OpenTarget::InNewTab) {
        writers.p1().write(NewTabRequest {
            url,
            pending_prompt: None,
        });
        return;
    }
    writers.p0().write(OpenRequest {
        url: Some(url),
        policy: if request.force_new {
            OpenPolicy::NewStack
        } else {
            OpenPolicy::FocusReusable
        },
    });
}

fn collection_view(
    trigger: On<UiEvent<ProjectCollectionViewRequest>>,
    hierarchy: SpaceHierarchy,
    mut collection_views: Query<&mut CollectionView, With<Space>>,
    pages: Query<(
        &PageMetadata,
        Option<&ProjectId>,
        Option<&ProjectPageCatalog>,
        Option<&Choices>,
        Has<ProjectCatalogTask>,
    )>,
    projects: Query<ProjectsRootQuery, ProjectsRootFilter>,
    registrations: Query<RegistrationData, RegistrationFilter>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let Some(space) = hierarchy.get(webview) else {
        return;
    };
    let view = trigger.event().payload.view;
    if let Ok(mut current) = collection_views.get_mut(space) {
        *current = view;
    }
    let mut state = match pages.get(webview) {
        Ok((_, _, Some(catalog), _, _)) => ProjectUiState {
            view: ProjectView::Catalog(ProjectCatalogView {
                entries: catalog.entries.clone(),
                operation_pending: catalog.operation_pending,
            }),
            collection_view: view,
        },
        Ok((page, Some(id), None, page_choices, has_pending)) => {
            let registrations = ProjectRegistrations(&registrations);
            projects
                .single()
                .ok()
                .and_then(|item| item.path().ok())
                .and_then(|root| {
                    let resolved_root = vmux_path::PathIdentity::resolve(root);
                    let registered = RecordLookup::from((
                        registrations.0,
                        resolved_root.as_path(),
                        id.0.as_str(),
                    ))
                    .0;
                    let path = match &registered {
                        Some(record) => record.directory.clone(),
                        None => ProjectResolveFn::from(registrations)(&id.0, root)?.ok()?,
                    };
                    let mut choices = page_choices.map_or_else(Vec::new, |c| c.0.clone());
                    let archived = ProjectSnapshotFn::from(registrations)(root).archived;
                    for choice in &mut choices {
                        choice.archived = archived.contains(&choice.url);
                    }
                    let name = registered.as_ref().map_or(&page.title, |r| &r.name).clone();
                    Some(ProjectUiState {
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
                        collection_view: view,
                    })
                })
                .unwrap_or_default()
        }
        _ => ProjectUiState::default(),
    };
    state.collection_view = view;
    commands.trigger(UiStateWrite::<ProjectUiState>::from_event(webview, &state));
}
