use std::path::{Path, PathBuf};

use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::prelude::{Commands, Entity, IntoScheduleConfigs, Query, Res};
use vmux_ecs::JobWake;
use vmux_profile::ProjectsRoot;
use vmux_project::contract::{ProjectDetailView, ProjectEntry};
use vmux_project::filesystem::{FileWake, FilesystemPlugin};
use vmux_project::{
    DirectoryLookup, ProjectId, ProjectPlugin, ProjectRoute, Record, RecordLookup,
    RegistrationData, RegistrationFilter, Root, RootReady, UrlLookup,
};

pub(super) use vmux_project::{
    PendingProjectArchive, PendingProjectRemoval, PendingProjectSave, ProjectSaved, Snapshot,
    StoreSet, WriteCompleted,
};

pub(super) struct ProjectStorePlugin;

impl Plugin for ProjectStorePlugin {
    fn build(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<ProjectPlugin>(),
            "Explorer requires ProjectPlugin in the application composition"
        );
        app.add_plugins(FilesystemPlugin)
            .add_systems(Update, bind.before(StoreSet::Load));
    }
}

fn bind(
    profiles: Query<(Entity, &ProjectsRoot, Option<&Root>)>,
    job_wake: Option<Res<JobWake>>,
    wake: Option<Res<FileWake>>,
    mut commands: Commands,
) {
    for (entity, directory, current) in &profiles {
        if current.is_none_or(|root| root.0 != directory.0.path()) {
            commands
                .entity(entity)
                .insert(Root(directory.0.path().to_path_buf()));
        }
    }
    if wake.is_none()
        && let Some(job_wake) = job_wake
    {
        commands.insert_resource(FileWake(job_wake.0.clone()));
    }
}

#[derive(Clone, Copy)]
pub(super) struct ProjectRegistrations<'a, 'w, 's>(
    pub(super) &'a Query<'w, 's, RegistrationData, RegistrationFilter>,
);

impl ProjectRegistrations<'_, '_, '_> {
    pub(super) fn localize_error(error: vmux_project::Error) -> String {
        let key = match error {
            vmux_project::Error::Conflict => "project-edit-conflict",
            vmux_project::Error::Duplicate => "project-already-exists",
            vmux_project::Error::InvalidName => "project-name-invalid",
            vmux_project::Error::NotFound => "error-page-not-found",
            vmux_project::Error::Unavailable(error) => return error,
        };
        vmux_i18n::translate(key)
    }

    pub(super) fn ready(&self, root: &Path) -> Result<bool, String> {
        RootReady::try_from((self.0, vmux_path::PathIdentity::resolve(root).as_path()))
            .map(|ready| ready.0)
            .map_err(Self::localize_error)
    }

    pub(super) fn snapshot(&self, root: &Path) -> Snapshot {
        Snapshot::from((self.0, vmux_path::PathIdentity::resolve(root).as_path()))
    }

    pub(super) fn get(&self, root: &Path, url: &str) -> Option<Record> {
        let root = vmux_path::PathIdentity::resolve(root);
        RecordLookup::from((self.0, root.as_path(), url)).0
    }

    pub(super) fn resolve(&self, url: &str, root: &Path) -> Option<Result<PathBuf, String>> {
        let root = PathBuf::from(vmux_path::PathIdentity::resolve(root));
        let root = root.as_path();
        if !ProjectRoute(url).is_page() {
            return None;
        }
        if let Err(error) = ProjectRoute(url).route_path(root)? {
            return Some(Err(error));
        }
        let directory = match DirectoryLookup::try_from((self.0, root, url)) {
            Ok(DirectoryLookup(directory)) => directory,
            Err(error) => return Some(Err(Self::localize_error(error))),
        };
        if let Some(directory) = directory {
            return Some(Ok(directory));
        }
        ProjectRoute(url).resolve(root)
    }

    pub(super) fn canonical_id(&self, root: &Path, url: &str) -> Option<ProjectId> {
        let path = self.resolve(url, root)?.ok()?;
        let id = if self.get(root, url).is_some() {
            url.to_string()
        } else {
            self.url_for_directory(root, &path)
                .unwrap_or_else(|| url.to_string())
        };
        Some(ProjectId(id))
    }

    pub(super) fn url_for_directory(&self, root: &Path, directory: &Path) -> Option<String> {
        let root = vmux_path::PathIdentity::resolve(root);
        let dir = vmux_path::PathIdentity::resolve(directory);
        UrlLookup::from((self.0, root.as_path(), dir.as_path())).0
    }

    pub(super) fn detail_view(
        &self,
        url: &str,
        root: &Path,
        choices: Vec<ProjectEntry>,
    ) -> Option<Result<(ProjectDetailView, PathBuf), String>> {
        let path = match self.resolve(url, root)? {
            Ok(path) => path,
            Err(error) => return Some(Err(error)),
        };
        let id = self
            .canonical_id(root, url)
            .unwrap_or_else(|| ProjectId(url.to_string()));
        let reg = self.get(root, &id.0);
        let name = reg.as_ref().map_or_else(
            || {
                path.file_name()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy()
                    .into_owned()
            },
            |r| r.name.clone(),
        );
        let detail = ProjectDetailView {
            identity: String::new(),
            id,
            name,
            path: reg
                .as_ref()
                .map_or(&path, |r| &r.directory)
                .to_string_lossy()
                .into_owned(),
            repository: reg.as_ref().and_then(|r| r.repository.clone()),
            revision: reg.as_ref().map_or(0, |r| r.revision),
            choices_pending: choices.is_empty(),
            choices,
        };
        Some(Ok((detail, path)))
    }
}
