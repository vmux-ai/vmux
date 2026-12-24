use std::path::{Path, PathBuf};

use bevy_app::prelude::*;
use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_ecs::prelude::{Commands, Entity, Name, Query, Res};
use vmux_ecs::profile::ProjectsRoot;
use vmux_ecs::{Cwd, JobWake};
use vmux_project::filesystem::{FileWake, FilesystemPlugin};
use vmux_project::{ProjectPlugin, Root};

use crate::project::{ProjectDetailView, ProjectEntry, ProjectId, ProjectRoute};

pub(super) use vmux_project::{
    ArchiveProjectRequest, ProjectSaved, RemoveProjectRequest, SaveProjectRequest, Snapshot,
    StoreSet, WriteCompleted,
};

pub(super) struct ProjectStorePlugin;

impl Plugin for ProjectStorePlugin {
    fn build(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<ProjectPlugin>(),
            "Editor requires ProjectPlugin in the application composition"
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
    pub(super) &'a vmux_project::Registrations<'w, 's>,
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
        self.0
            .ready(vmux_path::PathIdentity::resolve(root).as_path())
            .map_err(Self::localize_error)
    }

    pub(super) fn snapshot(&self, root: &Path) -> Snapshot {
        self.0
            .snapshot(vmux_path::PathIdentity::resolve(root).as_path())
    }

    pub(super) fn get(
        &self,
        root: &Path,
        url: &str,
    ) -> Option<(&Name, &Cwd, &vmux_project::Repository, &vmux_ecs::Revision)> {
        self.0
            .get(vmux_path::PathIdentity::resolve(root).as_path(), url)
    }

    pub(super) fn resolve(&self, url: &str, root: &Path) -> Option<Result<PathBuf, String>> {
        let root = PathBuf::from(vmux_path::PathIdentity::resolve(root));
        let root = root.as_path();
        if !ProjectRoute::is_page(url) {
            return None;
        }
        if let Err(error) = ProjectRoute::route_path(url, root)? {
            return Some(Err(error));
        }
        let directory = match self.0.directory(root, url) {
            Ok(directory) => directory,
            Err(error) => return Some(Err(Self::localize_error(error))),
        };
        if let Some(directory) = directory {
            return Some(Ok(directory));
        }
        ProjectRoute::resolve(url, root)
    }

    pub(super) fn canonical_id(&self, root: &Path, url: &str) -> Option<vmux_project::ProjectId> {
        let path = self.resolve(url, root)?.ok()?;
        let id = if self.get(root, url).is_some() {
            url.to_string()
        } else {
            self.url_for_directory(root, &path)
                .unwrap_or_else(|| url.to_string())
        };
        Some(vmux_project::ProjectId(id))
    }

    pub(super) fn url_for_directory(&self, root: &Path, directory: &Path) -> Option<String> {
        self.0.url_for_directory(
            vmux_path::PathIdentity::resolve(root).as_path(),
            vmux_path::PathIdentity::resolve(directory).as_path(),
        )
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
        let name = reg.map_or_else(
            || {
                path.file_name()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy()
                    .into_owned()
            },
            |(r, ..)| r.as_str().to_string(),
        );
        let detail = ProjectDetailView {
            identity: String::new(),
            id,
            name,
            path: reg.map_or(&path, |r| &r.1.0).to_string_lossy().into_owned(),
            repository: reg.and_then(|r| r.2.0.clone()),
            revision: reg.map_or(0, |r| r.3.0),
            choices_pending: choices.is_empty(),
            choices,
        };
        Some(Ok((detail, path)))
    }
}
