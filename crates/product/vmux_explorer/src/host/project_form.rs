use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::Task;
#[cfg(test)]
use vmux_ecs::UiEvent;
use vmux_ecs::UiEventPlugin;
use vmux_git::{
    RepositoryProvisionCompleted, RepositoryProvisionOperation, RepositoryProvisionRequest,
};
use vmux_project::contract::{
    ProjectActionMenuRequest, ProjectDeleteConfirmRequest, ProjectFolderPickRequest,
    ProjectFormCloseRequest, ProjectFormNameRequest, ProjectFormOpenRequest,
    ProjectFormRepositoryRequest, ProjectFormSourceRequest, ProjectFormUiState, ProjectSaveRequest,
    ProjectSessionsViewRequest, ProjectSource,
};
use vmux_project::{AttachedProjectRoute, ProjectId, ProjectRoute, RoutePath};
use vmux_window::dialog::NativeDialogPlugin;

use super::project::{GitHubRepository, ProjectName};
use super::project_store::{ProjectErrorFormatter, ProjectStorePlugin};

mod draft;
mod intake;
mod pipeline;

pub(super) struct ProjectFormPlugin;

impl Plugin for ProjectFormPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            NativeDialogPlugin,
            vmux_ecs::UiStatePlugin::<ProjectFormUiState>::default(),
        ))
        .add_plugins((
            UiEventPlugin::<ProjectFormOpenRequest>::default(),
            UiEventPlugin::<ProjectFormCloseRequest>::default(),
            UiEventPlugin::<ProjectFormNameRequest>::default(),
            UiEventPlugin::<ProjectFormSourceRequest>::default(),
            UiEventPlugin::<ProjectFormRepositoryRequest>::default(),
            UiEventPlugin::<ProjectActionMenuRequest>::default(),
            UiEventPlugin::<ProjectDeleteConfirmRequest>::default(),
            UiEventPlugin::<ProjectSessionsViewRequest>::default(),
            UiEventPlugin::<ProjectSaveRequest>::default(),
            UiEventPlugin::<ProjectFolderPickRequest>::default(),
        ))
        .add_message::<RepositoryProvisionRequest>()
        .add_message::<RepositoryProvisionCompleted>()
        .add_plugins((
            draft::DraftPlugin,
            intake::IntakePlugin,
            pipeline::PipelinePlugin,
        ));
    }
}

#[derive(Component)]
struct SelectedFolder {
    request_id: String,
    directory: PathBuf,
}

#[derive(Component)]
struct FolderTask {
    webview: Entity,
    request_id: String,
}

#[derive(Component)]
struct SaveDraft {
    root: PathBuf,
    webview: Entity,
    request: ProjectSaveRequest,
    selected: Option<PathBuf>,
}

#[derive(Component)]
struct PreparationTask {
    webview: Entity,
    request_id: String,
    task: Task<Result<SavePlan, String>>,
}

#[derive(Component)]
struct PreparedSave {
    plan: SavePlan,
    webview: Entity,
}

#[derive(Component)]
struct ValidationTask {
    webview: Entity,
    request_id: String,
    task: Task<Result<SavePlan, String>>,
}

#[derive(Component)]
struct PendingCommit {
    webview: Entity,
    request_id: String,
}

#[derive(Clone)]
struct SavePlan {
    root: PathBuf,
    request: ProjectSaveRequest,
    directory: PathBuf,
    id: ProjectId,
    repository: Option<String>,
    provision: Option<RepositoryProvisionOperation>,
}

impl
    TryFrom<(
        PathBuf,
        ProjectSaveRequest,
        Option<PathBuf>,
        Option<PathBuf>,
    )> for SavePlan
{
    type Error = String;

    fn try_from(
        (root, request, selected, current): (
            PathBuf,
            ProjectSaveRequest,
            Option<PathBuf>,
            Option<PathBuf>,
        ),
    ) -> Result<Self, Self::Error> {
        let name = request.name.trim();
        if name.is_empty() || name.len() > 256 || name.contains(['\0', '\n', '\r']) {
            return Err(vmux_i18n::translate("project-name-invalid"));
        }
        let root = root.canonicalize().map_err(|error| error.to_string())?;
        let (directory, repository, provision) = match &request.source {
            ProjectSource::New => {
                if current.is_some() {
                    return Err(vmux_i18n::translate("project-name-invalid"));
                }
                let parsed = ProjectName::try_from(name)?;
                let destination = root.join(&parsed.0);
                if destination.exists() {
                    return Err(vmux_i18n::translate("project-already-exists"));
                }
                let operation = RepositoryProvisionOperation::Initialize {
                    destination: destination.clone(),
                    initial_branch: "main".to_string(),
                };
                (destination, None, Some(operation))
            }
            ProjectSource::Local(path) => {
                let directory = PathBuf::from(path);
                if selected.as_ref() != Some(&directory) && current.as_ref() != Some(&directory) {
                    return Err(vmux_i18n::translate("agent-project-choose"));
                }
                let alias = if current.is_none() {
                    let selected = directory
                        .canonicalize()
                        .map_err(|error| error.to_string())?;
                    if !selected.join(".git").exists() {
                        return Err(vmux_i18n::translate("project-import-not-repository"));
                    }
                    let url = AttachedProjectRoute::try_from((
                        "vmux",
                        root.as_path(),
                        selected.as_path(),
                    ))
                    .map(|route| route.0)
                    .map_err(ProjectErrorFormatter::from(ProjectStorePlugin))?;
                    RoutePath::from((ProjectRoute(&url), root.as_path()))
                        .0
                        .ok_or_else(|| vmux_i18n::translate("project-name-invalid"))??
                } else {
                    directory
                };
                (alias, None, None)
            }
            ProjectSource::Github(value) => {
                let repository = GitHubRepository::try_from(value.as_str())?;
                let directory = root
                    .join("github.com")
                    .join(&repository.owner)
                    .join(&repository.name);
                let remote = repository.remote;
                if current.as_ref() == Some(&directory) {
                    (directory, Some(remote), None)
                } else {
                    if !vmux_path::PathIdentity::resolve(&directory)
                        .as_path()
                        .starts_with(vmux_path::PathIdentity::resolve(&root).as_path())
                    {
                        return Err(vmux_i18n::translate("project-clone-invalid"));
                    }
                    if directory.exists() {
                        return Err(vmux_i18n::translate("project-already-exists"));
                    }
                    let operation = RepositoryProvisionOperation::Clone {
                        remote: remote.clone(),
                        destination: directory.clone(),
                    };
                    (directory, Some(remote), Some(operation))
                }
            }
        };
        let id = match &request.project {
            Some(id) => id.clone(),
            None => ProjectId(format!("{}{}", crate::PROJECTS_ROOT, uuid::Uuid::new_v4())),
        };
        Ok(Self {
            root,
            request,
            directory,
            id,
            repository,
            provision,
        })
    }
}

#[derive(Component, Default)]
struct ProjectFormSession {
    url: String,
    state: ProjectFormUiState,
}

struct FinishFormFeedback {
    webview: Entity,
    request_id: String,
    result: Result<Option<PathBuf>, String>,
    saved: Option<ProjectId>,
}

impl Command for FinishFormFeedback {
    type Out = ();

    fn apply(self, world: &mut World) {
        let published = if let Some(mut session) = world.get_mut::<ProjectFormSession>(self.webview)
        {
            if session.state.request_id != self.request_id {
                return;
            }
            session.state.pending = false;
            if let Ok(Some(path)) = &self.result {
                let folder = path.to_string_lossy().into_owned();
                session.state.folder = Some(folder.clone());
                session.state.directory = folder;
                if !session.state.name_edited {
                    session.state.name = path
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_default();
                }
            }
            session.state.error = self.result.err();
            if self.saved.is_some() {
                session.state.open = false;
            }
            session.state.saved = self.saved;
            session.state.clone()
        } else {
            ProjectFormUiState {
                request_id: self.request_id,
                folder: self
                    .result
                    .as_ref()
                    .ok()
                    .and_then(|path| path.as_ref().map(|p| p.to_string_lossy().into_owned())),
                pending: false,
                error: self.result.err(),
                saved: self.saved,
                ..Default::default()
            }
        };
        world.trigger(vmux_ecs::UiStateWrite::<ProjectFormUiState>::from_event(
            self.webview,
            &published,
        ));
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;
    use std::thread;
    use std::time::{Duration, Instant};

    use bevy_ecs::system::SystemState;
    use vmux_cef::prelude::Browsers;
    use vmux_project::contract::{ProjectUiState, ProjectView};

    use super::*;
    use crate::host::project_store::{ProjectRegistrations, ProjectResolveFn, ProjectSnapshotFn};

    struct Form {
        app: App,
        view: Entity,
    }

    impl Form {
        fn at(root: &Path, url: &str) -> Self {
            let mut app = App::new();
            app.add_plugins((
                (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
                vmux_ecs::OperationPlugin,
                vmux_project::ProjectPlugin,
                super::super::project::ProjectPagePlugin,
            ))
            .insert_non_send(Browsers::default())
            .add_observer(Self::deliver);
            app.world_mut()
                .spawn(vmux_contract::AppearanceState::default());
            app.world_mut().spawn(vmux_profile::ProjectsRoot(
                vmux_profile::ProjectsDirectory::try_from(root.to_path_buf()).unwrap(),
            ));
            let view = app
                .world_mut()
                .spawn((
                    vmux_ecs::PageMetadata {
                        url: url.to_string(),
                        ..Default::default()
                    },
                    vmux_ecs::UiIpcGeneration(1),
                    vmux_ecs::UiIpcNavigationRevision(1),
                    vmux_ecs::UiIpcEpoch(1),
                    vmux_ecs::UiIpcReady,
                ))
                .id();
            app.world_mut()
                .non_send_mut::<Browsers>()
                .set_externally_hosted(view);
            app.world_mut().spawn(vmux_api::UiEventPermissions {
                url: crate::PROJECTS_ROOT,
                owns_subtree: true,
                permissions: &["ProjectUiState", "ProjectFormUiState"],
            });
            Self { app, view }
        }

        fn deliver(event: On<vmux_ecs::UiEmitEvent>) {
            event.receipt.mark_delivered();
        }

        fn snapshot(&mut self, root: &Path) -> super::super::project_store::Snapshot {
            let mut state = SystemState::<
                Query<vmux_project::RegistrationData, vmux_project::RegistrationFilter>,
            >::new(self.app.world_mut());
            let registrations = state.get(self.app.world()).unwrap();
            ProjectSnapshotFn::from(ProjectRegistrations(&registrations))(root)
        }

        fn resolve(&mut self, root: &Path, url: &str) -> PathBuf {
            let mut state = SystemState::<
                Query<vmux_project::RegistrationData, vmux_project::RegistrationFilter>,
            >::new(self.app.world_mut());
            let registrations = state.get(self.app.world()).unwrap();
            ProjectResolveFn::from(ProjectRegistrations(&registrations))(url, root)
                .unwrap()
                .unwrap()
        }

        fn submit(&mut self, project: Option<ProjectId>, source: ProjectSource) {
            self.app.world_mut().trigger(UiEvent {
                page: self.view,
                payload: ProjectSaveRequest {
                    request_id: "form".into(),
                    project,
                    revision: 0,
                    name: "Chosen name".into(),
                    source,
                },
            });
        }

        fn next_provision(&mut self) -> RepositoryProvisionRequest {
            let deadline = Instant::now() + Duration::from_secs(3);
            loop {
                self.app.update();
                let mut requests = self
                    .app
                    .world_mut()
                    .resource_mut::<Messages<RepositoryProvisionRequest>>();
                if let Some(request) = requests.drain().next() {
                    return request;
                }
                assert!(
                    Instant::now() < deadline,
                    "provision request was not dispatched"
                );
                thread::yield_now();
            }
        }

        fn complete(&mut self, request: RepositoryProvisionRequest, result: Result<(), String>) {
            self.app
                .world_mut()
                .write_message(RepositoryProvisionCompleted {
                    requester: request.requester,
                    result,
                });
        }

        fn outcome(&mut self) -> ProjectFormUiState {
            let deadline = Instant::now() + Duration::from_secs(3);
            loop {
                self.app.update();
                if let Some(state) = self
                    .app
                    .world()
                    .get::<vmux_ecs::UiState<ProjectFormUiState>>(self.view)
                    .and_then(|state| state.retained.as_ref())
                    && state.request_id == "form"
                    && !state.pending
                {
                    return state.clone();
                }
                assert!(Instant::now() < deadline, "form result was not published");
                thread::yield_now();
            }
        }
    }

    #[test]
    fn accepted_save_completes_after_its_webview_is_removed() {
        let root = vmux_test::TempDir::new("vmux-exp-src-host-project-form").unwrap();
        let mut form = Form::at(root.path(), crate::PROJECTS_ROOT);
        form.submit(None, ProjectSource::Github("example/repository".into()));
        let request = form.next_provision();
        let operation = request.requester;
        let RepositoryProvisionOperation::Clone { destination, .. } = &request.operation else {
            panic!("expected clone");
        };
        fs::create_dir_all(destination.join(".git")).unwrap();
        form.app.world_mut().despawn(form.view);
        form.complete(request, Ok(()));
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            form.app.update();
            if form.app.world().get::<vmux_ecs::OperationState>(operation)
                == Some(&vmux_ecs::OperationState::Succeeded)
            {
                break;
            }
            assert!(Instant::now() < deadline, "accepted save did not finish");
            thread::yield_now();
        }
        let snapshot = form.snapshot(root.path());
        assert_eq!(snapshot.projects.len(), 1);
        assert_eq!(
            snapshot.projects.values().next().unwrap().name,
            "Chosen name"
        );
        assert!(root.path().join(".projects.ron").is_file());
    }

    #[test]
    fn github_clone_registers_only_after_provisioning_succeeds() {
        let root = vmux_test::TempDir::new("vmux-exp-src-host-project-form").unwrap();
        let mut form = Form::at(root.path(), crate::PROJECTS_ROOT);
        form.submit(None, ProjectSource::Github("example/repository".into()));
        let request = form.next_provision();
        let RepositoryProvisionOperation::Clone {
            remote,
            destination,
        } = &request.operation
        else {
            panic!("expected clone");
        };
        assert_eq!(remote, "https://github.com/example/repository.git");
        assert!(form.snapshot(root.path()).projects.is_empty());
        fs::create_dir_all(destination.join(".git")).unwrap();
        form.complete(request, Ok(()));
        let outcome = form.outcome();
        let id = outcome.saved.unwrap();
        let registry = form.snapshot(root.path());
        let record = registry.projects.get(&id.0).unwrap();
        assert_eq!(record.name.as_str(), "Chosen name");
        assert_eq!(
            record.repository.as_deref(),
            Some("https://github.com/example/repository.git")
        );
        assert_eq!(
            form.resolve(root.path(), &id.0),
            root.path()
                .join("github.com/example/repository")
                .canonicalize()
                .unwrap()
        );
    }

    #[test]
    fn failed_clone_keeps_the_previous_project_registration_and_form_error() {
        let root = vmux_test::TempDir::new("vmux-exp-src-host-project-form").unwrap();
        let old = root.path().join("old");
        fs::create_dir_all(old.join(".git")).unwrap();
        fs::write(old.join("work.txt"), "keep").unwrap();
        let id = ProjectId("vmux://projects/old".into());
        let mut form = Form::at(root.path(), crate::PROJECTS_ROOT);
        form.submit(
            Some(id.clone()),
            ProjectSource::Github("example/repository".into()),
        );
        let request = form.next_provision();
        form.complete(request, Err("clone refused".into()));
        let outcome = form.outcome();
        assert_eq!(outcome.error.as_deref(), Some("clone refused"));
        assert!(outcome.saved.is_none());
        assert!(!form.snapshot(root.path()).projects.contains_key(&id.0));
        assert_eq!(
            form.resolve(root.path(), &id.0),
            old.canonicalize().unwrap()
        );
        assert_eq!(fs::read_to_string(old.join("work.txt")).unwrap(), "keep");
    }

    #[test]
    fn editing_a_local_source_keeps_the_project_url_and_previous_files() {
        let root = vmux_test::TempDir::new("vmux-exp-src-host-project-form").unwrap();
        let old = root.path().join("old");
        let next = vmux_test::TempDir::new("vmux-exp-src-host-project-form").unwrap();
        fs::create_dir_all(old.join(".git")).unwrap();
        fs::create_dir_all(next.path().join(".git")).unwrap();
        fs::write(old.join("work.txt"), "keep").unwrap();
        let id = ProjectId("vmux://projects/old".into());
        let mut form = Form::at(root.path(), &id.0);
        form.app
            .world_mut()
            .entity_mut(form.view)
            .insert(SelectedFolder {
                request_id: "form".into(),
                directory: next.path().to_path_buf(),
            });
        form.submit(
            Some(id.clone()),
            ProjectSource::Local(next.path().to_string_lossy().into_owned()),
        );
        let outcome = form.outcome();
        assert_eq!(outcome.saved, Some(id.clone()));
        assert_eq!(
            form.resolve(root.path(), &id.0),
            next.path().canonicalize().unwrap()
        );
        assert_eq!(fs::read_to_string(old.join("work.txt")).unwrap(), "keep");
        form.app.update();
        let state = (form
            .app
            .world()
            .get::<vmux_ecs::UiState<ProjectUiState>>(form.view)
            .unwrap())
        .retained
        .as_ref()
        .unwrap();
        let ProjectView::Detail(detail) = &state.view else {
            panic!("project detail must stay open");
        };
        assert_eq!(detail.id, id);
        assert_eq!(detail.name, "Chosen name");
        assert_eq!(
            PathBuf::from(&detail.path),
            next.path().canonicalize().unwrap()
        );
    }
}
