use super::*;
use std::collections::BTreeSet;
use vmux_ecs::OperationState;
use vmux_ecs::UiEvent;
use vmux_git::{RepositoryProvisionCompleted, RepositoryProvisionRequest};
use vmux_project::filesystem::FileStore;
use vmux_session::{SessionSummary, StageSummary};

mod actions;
mod catalog;

struct ProjectPage {
    app: App,
    view: Entity,
}

impl ProjectPage {
    fn deliver_frame(event: On<vmux_ecs::UiEmitEvent>) {
        event.receipt.mark_delivered();
    }

    fn seed(snapshot: Snapshot, root: &Path) -> Result<BTreeSet<String>, vmux_project::Error> {
        FileStore::write(
            vmux_project::WriteTaskRequest {
                ticket: vmux_project::Ticket {
                    owner: Entity::PLACEHOLDER,
                    directory: root.to_path_buf(),
                    generation: 0,
                },
                snapshot,
            },
            root,
        )
    }

    fn registered_at(root: &Path, url: &str, projects: &[(&str, &str, &Path)]) -> Self {
        let mut snapshot = Snapshot::default();
        for (id, name, directory) in projects {
            snapshot.projects.insert(
                (*id).to_string(),
                vmux_project::Record {
                    name: (*name).to_string(),
                    directory: directory.canonicalize().unwrap(),
                    repository: None,
                    revision: 1,
                },
            );
        }
        ProjectPage::seed(snapshot, root).unwrap();
        Self::at(root, url)
    }

    fn at(root: &Path, url: &str) -> Self {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            vmux_ecs::OperationPlugin,
            vmux_project::ProjectPlugin,
            ProjectPagePlugin,
        ))
        .init_resource::<vmux_setting::AppearanceSettings>()
        .init_resource::<vmux_space::SpaceConfig>()
        .add_message::<RepositoryProvisionCompleted>()
        .add_message::<RepositoryProvisionRequest>()
        .insert_non_send(bevy_cef::prelude::Browsers::default())
        .add_observer(Self::deliver_frame);
        app.world_mut().spawn(vmux_ecs::profile::ProjectsRoot(
            vmux_ecs::profile::ProjectsDirectory::ensure_at(root.to_path_buf()).unwrap(),
        ));
        let mut registrations =
            bevy_ecs::system::SystemState::<vmux_project::Registrations>::new(app.world_mut());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        loop {
            app.update();
            let current = registrations.get(app.world()).unwrap();
            match ProjectRegistrations(&current).ready(root) {
                Ok(true) => break,
                Ok(false) => {}
                Err(error) => panic!("project registrations must load: {error}"),
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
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
            permissions: &["ProjectUiState"],
        });
        Self { app, view }
    }

    fn remove(&mut self, url: &str) -> Entity {
        self.app.world_mut().trigger(UiEvent {
            page: self.view,
            payload: ProjectDeleteRequest {
                url: url.to_string(),
            },
        });
        self.app.world_mut().flush();
        let mut pending = self
            .app
            .world_mut()
            .query_filtered::<Entity, With<PendingProjectOperation>>();
        pending.single(self.app.world()).unwrap()
    }

    fn archive(&mut self, url: &str) {
        self.app.world_mut().trigger(UiEvent {
            page: self.view,
            payload: ProjectArchiveRequest {
                url: url.to_string(),
                archived: true,
            },
        });
        self.app.world_mut().flush();
        let operation = self
            .app
            .world_mut()
            .query_filtered::<Entity, With<PendingArchive>>()
            .single(self.app.world())
            .unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while self.app.world().get::<PendingArchive>(operation).is_some() {
            self.app.update();
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert_eq!(
            self.app.world().get::<OperationState>(operation),
            Some(&OperationState::Succeeded)
        );
    }

    fn wait_for_operation(&mut self, operation: Entity) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        loop {
            self.app.update();
            if self
                .app
                .world()
                .get::<PendingProjectOperation>(operation)
                .is_none()
            {
                return;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    fn wait_for_catalog(&mut self) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        loop {
            self.app.update();
            let ready = self
                .app
                .world()
                .get::<vmux_ecs::UiState<ProjectUiState>>(self.view)
                .and_then(|state| state.retained.as_ref())
                .is_some_and(|state| matches!(state.view, ProjectView::Catalog(_)));
            if ready
                && self
                    .app
                    .world()
                    .get::<ProjectCatalogTask>(self.view)
                    .is_none()
            {
                return;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    fn wait_for_choices(&mut self) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        loop {
            self.app.update();
            let ready = self
                .app
                .world()
                .get::<vmux_ecs::UiState<ProjectUiState>>(self.view)
                .and_then(|state| state.retained.as_ref())
                .is_some_and(|state| match &state.view {
                    ProjectView::Detail(detail) => !detail.choices_pending,
                    _ => false,
                });
            if ready {
                return;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
    }
}
