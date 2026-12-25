use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_tasks::Task;
#[cfg(test)]
use vmux_ecs::UiEvent;
use vmux_ecs::UiIpcEventPlugin;
use vmux_git::{
    RepositoryProvisionCompleted, RepositoryProvisionOperation, RepositoryProvisionRequest,
};
use vmux_project::contract::{
    ProjectActionMenuRequest, ProjectDeleteConfirmRequest, ProjectFolderPickRequest,
    ProjectFormCloseRequest, ProjectFormNameRequest, ProjectFormOpenRequest,
    ProjectFormRepositoryRequest, ProjectFormSourceRequest, ProjectFormUiState, ProjectSaveRequest,
    ProjectSessionsViewRequest, ProjectSource,
};
use vmux_project::{ProjectId, ProjectRoute};
use vmux_window::dialog::NativeDialogPlugin;

use super::project::{GitHubRepository, ProjectImport, ProjectName};

mod draft;
mod intake;
mod pipeline;

pub(super) struct ProjectFormPlugin;

impl Plugin for ProjectFormPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            NativeDialogPlugin,
            vmux_ecs::UiStatePlugin::<ProjectFormUiState>::default(),
            UiIpcEventPlugin::<(
                ProjectFormOpenRequest,
                ProjectFormCloseRequest,
                ProjectFormNameRequest,
                ProjectFormSourceRequest,
                ProjectFormRepositoryRequest,
                ProjectActionMenuRequest,
                ProjectDeleteConfirmRequest,
                ProjectSessionsViewRequest,
                ProjectSaveRequest,
                ProjectFolderPickRequest,
            )>::default(),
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

impl SavePlan {
    fn prepare(
        root: PathBuf,
        request: ProjectSaveRequest,
        selected: Option<PathBuf>,
        current: Option<PathBuf>,
    ) -> Result<Self, String> {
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
                let operation = ProjectName::parse(name)?.provision(&root)?;
                let RepositoryProvisionOperation::Initialize { destination, .. } = &operation
                else {
                    unreachable!()
                };
                (destination.clone(), None, Some(operation))
            }
            ProjectSource::Local(path) => {
                let directory = PathBuf::from(path);
                if selected.as_ref() != Some(&directory) && current.as_ref() != Some(&directory) {
                    return Err(vmux_i18n::translate("agent-project-choose"));
                }
                let alias = if current.is_none() {
                    ProjectImport(&root).register(&directory)?
                } else {
                    directory
                };
                (alias, None, None)
            }
            ProjectSource::Github(value) => {
                let repository = GitHubRepository::parse(value)?;
                let directory = repository.destination(&root);
                let remote = repository.remote().to_string();
                if current.as_ref() == Some(&directory) {
                    (directory, Some(remote), None)
                } else {
                    let operation = repository.provision(&root)?;
                    (directory, Some(remote), Some(operation))
                }
            }
        };
        let id = match &request.project {
            Some(id) => id.clone(),
            None => ProjectId(format!("{}{}", ProjectRoute::ROOT, uuid::Uuid::new_v4())),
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

    fn validate(mut self) -> Result<Self, String> {
        self.directory = self
            .directory
            .canonicalize()
            .map_err(|error| error.to_string())?;
        if !self.directory.join(".git").exists() {
            return Err(vmux_i18n::translate("project-import-not-repository"));
        }
        Ok(self)
    }
}

#[derive(Component, Default)]
struct ProjectFormSession {
    url: String,
    state: ProjectFormUiState,
}

#[derive(SystemParam)]
struct Feedback<'w, 's> {
    sessions: Query<'w, 's, &'static mut ProjectFormSession>,
    commands: Commands<'w, 's>,
}

impl Feedback<'_, '_> {
    fn matches(&self, webview: Entity, request_id: &str) -> bool {
        self.sessions
            .get(webview)
            .is_ok_and(|session| session.state.request_id == request_id)
    }

    fn start(&mut self, webview: Entity, request_id: &str) -> bool {
        let published = match self.sessions.get_mut(webview) {
            Ok(mut session) => {
                if session.state.request_id == request_id && session.state.pending {
                    return false;
                }
                if session.state.request_id != request_id {
                    session.state.folder = None;
                }
                session.state.request_id = request_id.to_string();
                session.state.pending = true;
                session.state.error = None;
                session.state.saved = None;
                session.state.clone()
            }
            Err(_) => {
                let state = ProjectFormUiState {
                    request_id: request_id.to_string(),
                    pending: true,
                    ..Default::default()
                };
                self.commands.entity(webview).insert(ProjectFormSession {
                    url: String::new(),
                    state: state.clone(),
                });
                state
            }
        };
        self.commands
            .trigger(vmux_ecs::UiStateWrite::<ProjectFormUiState>::from_event(
                webview, &published,
            ));
        true
    }

    fn finish(
        &mut self,
        webview: Entity,
        request_id: &str,
        result: Result<Option<PathBuf>, String>,
        saved: Option<ProjectId>,
    ) {
        let published = if let Ok(mut session) = self.sessions.get_mut(webview) {
            if session.state.request_id != request_id {
                return;
            }
            session.state.pending = false;
            if let Ok(Some(path)) = &result {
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
            session.state.error = result.err();
            if saved.is_some() {
                session.state.open = false;
            }
            session.state.saved = saved;
            session.state.clone()
        } else {
            ProjectFormUiState {
                request_id: request_id.to_string(),
                folder: result
                    .as_ref()
                    .ok()
                    .and_then(|path| path.as_ref().map(|p| p.to_string_lossy().into_owned())),
                pending: false,
                error: result.err(),
                saved,
                ..Default::default()
            }
        };
        self.commands
            .trigger(vmux_ecs::UiStateWrite::<ProjectFormUiState>::from_event(
                webview, &published,
            ));
    }
}

#[cfg(test)]
mod tests {
    use vmux_project::contract::{ProjectUiState, ProjectView};

    use super::*;
    use crate::host::project_store::ProjectRegistrations;

    struct Form {
        app: App,
        view: Entity,
    }

    impl Form {
        fn at(root: &std::path::Path, url: &str) -> Self {
            let mut app = App::new();
            app.add_plugins((
                (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
                vmux_ecs::OperationPlugin,
                vmux_project::ProjectPlugin,
                super::super::project::ProjectPagePlugin,
            ))
            .init_resource::<vmux_ecs::AppearanceState>()
            .insert_non_send(bevy_cef::prelude::Browsers::default())
            .add_observer(Self::deliver);
            app.world_mut().spawn(vmux_ecs::profile::ProjectsRoot(
                vmux_ecs::profile::ProjectsDirectory::ensure_at(root.to_path_buf()).unwrap(),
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
                .non_send_mut::<bevy_cef::prelude::Browsers>()
                .set_externally_hosted(view);
            app.world_mut().spawn(vmux_api::UiEventPermissions {
                url: ProjectRoute::ROOT,
                owns_subtree: true,
                permissions: &["ProjectUiState", "ProjectFormUiState"],
            });
            Self { app, view }
        }

        fn deliver(event: On<vmux_ecs::UiEmitEvent>) {
            event.receipt.mark_delivered();
        }

        fn snapshot(&mut self, root: &std::path::Path) -> super::super::project_store::Snapshot {
            let mut state = bevy_ecs::system::SystemState::<vmux_project::Registrations>::new(
                self.app.world_mut(),
            );
            let registrations = state.get(self.app.world()).unwrap();
            ProjectRegistrations(&registrations).snapshot(root)
        }

        fn resolve(&mut self, root: &std::path::Path, url: &str) -> std::path::PathBuf {
            let mut state = bevy_ecs::system::SystemState::<vmux_project::Registrations>::new(
                self.app.world_mut(),
            );
            let registrations = state.get(self.app.world()).unwrap();
            ProjectRegistrations(&registrations)
                .resolve(url, root)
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
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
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
                    std::time::Instant::now() < deadline,
                    "provision request was not dispatched"
                );
                std::thread::yield_now();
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
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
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
                assert!(
                    std::time::Instant::now() < deadline,
                    "form result was not published"
                );
                std::thread::yield_now();
            }
        }
    }

    #[test]
    fn accepted_save_completes_after_its_webview_is_removed() {
        let root = vmux_test::TestTempDir::new("vmux-exp-src-host-project-form").unwrap();
        let mut form = Form::at(root.path(), ProjectRoute::ROOT);
        form.submit(None, ProjectSource::Github("example/repository".into()));
        let request = form.next_provision();
        let operation = request.requester;
        let RepositoryProvisionOperation::Clone { destination, .. } = &request.operation else {
            panic!("expected clone");
        };
        std::fs::create_dir_all(destination.join(".git")).unwrap();
        form.app.world_mut().despawn(form.view);
        form.complete(request, Ok(()));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        loop {
            form.app.update();
            if form.app.world().get::<vmux_ecs::OperationState>(operation)
                == Some(&vmux_ecs::OperationState::Succeeded)
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "accepted save did not finish"
            );
            std::thread::yield_now();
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
        let root = vmux_test::TestTempDir::new("vmux-exp-src-host-project-form").unwrap();
        let mut form = Form::at(root.path(), ProjectRoute::ROOT);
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
        std::fs::create_dir_all(destination.join(".git")).unwrap();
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
        let root = vmux_test::TestTempDir::new("vmux-exp-src-host-project-form").unwrap();
        let old = root.path().join("old");
        std::fs::create_dir_all(old.join(".git")).unwrap();
        std::fs::write(old.join("work.txt"), "keep").unwrap();
        let id = ProjectId("vmux://projects/old".into());
        let mut form = Form::at(root.path(), ProjectRoute::ROOT);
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
        assert_eq!(
            std::fs::read_to_string(old.join("work.txt")).unwrap(),
            "keep"
        );
    }

    #[test]
    fn editing_a_local_source_keeps_the_project_url_and_previous_files() {
        let root = vmux_test::TestTempDir::new("vmux-exp-src-host-project-form").unwrap();
        let old = root.path().join("old");
        let next = vmux_test::TestTempDir::new("vmux-exp-src-host-project-form").unwrap();
        std::fs::create_dir_all(old.join(".git")).unwrap();
        std::fs::create_dir_all(next.path().join(".git")).unwrap();
        std::fs::write(old.join("work.txt"), "keep").unwrap();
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
        assert_eq!(
            std::fs::read_to_string(old.join("work.txt")).unwrap(),
            "keep"
        );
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
