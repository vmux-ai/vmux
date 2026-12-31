use std::path::{Path, PathBuf};

use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::prelude::{Commands, Entity, IntoScheduleConfigs, Query, Res};
use vmux_ecs::JobWake;
use vmux_profile::ProjectsRoot;
use vmux_project::contract::{ProjectDetailView, ProjectEntry};
use vmux_project::filesystem::{FileWake, FilesystemPlugin};
use vmux_project::{
    DirectoryLookup, ProjectId, ProjectPlugin, ProjectRoute, RecordLookup, RegistrationData,
    RegistrationFilter, ResolvedRoute, Root, RoutePath, UrlLookup,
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
        if current.is_none_or(|root| root.0 != directory.0.0) {
            commands.entity(entity).insert(Root(directory.0.0.clone()));
        }
    }
    if wake.is_none()
        && let Some(job_wake) = job_wake
    {
        commands.insert_resource(FileWake(job_wake.0.clone()));
    }
}

pub(super) type ProjectErrorFormatter = fn(vmux_project::Error) -> String;

impl From<ProjectStorePlugin> for ProjectErrorFormatter {
    fn from(_: ProjectStorePlugin) -> Self {
        |error| {
            let key = match error {
                vmux_project::Error::Conflict => "project-edit-conflict",
                vmux_project::Error::Duplicate => "project-already-exists",
                vmux_project::Error::InvalidName => "project-name-invalid",
                vmux_project::Error::NotFound => "error-page-not-found",
                vmux_project::Error::Unavailable(error) => return error,
            };
            vmux_i18n::translate(key)
        }
    }
}

pub(super) type ProjectSnapshotFn<'a> = Box<dyn Fn(&Path) -> Snapshot + 'a>;
pub(super) type ProjectResolveFn<'a> =
    Box<dyn Fn(&str, &Path) -> Option<Result<PathBuf, String>> + 'a>;
pub(super) type ProjectCanonicalIdFn<'a> = Box<dyn Fn(&Path, &str) -> Option<ProjectId> + 'a>;
pub(super) type ProjectDetailViewFn<'a> = Box<
    dyn Fn(&str, &Path, Vec<ProjectEntry>) -> Option<Result<(ProjectDetailView, PathBuf), String>>
        + 'a,
>;

#[derive(Clone, Copy)]
pub(super) struct ProjectRegistrations<'a, 'w, 's>(
    pub(super) &'a Query<'w, 's, RegistrationData, RegistrationFilter>,
);

impl<'a, 'w, 's> From<ProjectRegistrations<'a, 'w, 's>> for ProjectSnapshotFn<'a> {
    fn from(registrations: ProjectRegistrations<'a, 'w, 's>) -> Self {
        let query = registrations.0;
        Box::new(move |root: &Path| {
            Snapshot::from((query, vmux_path::PathIdentity::resolve(root).as_path()))
        })
    }
}

impl<'a, 'w, 's> From<ProjectRegistrations<'a, 'w, 's>> for ProjectResolveFn<'a> {
    fn from(registrations: ProjectRegistrations<'a, 'w, 's>) -> Self {
        let query = registrations.0;
        Box::new(move |url: &str, root: &Path| {
            let root = PathBuf::from(vmux_path::PathIdentity::resolve(root));
            let root = root.as_path();
            if <&str>::try_from(ProjectRoute(url)).is_err() {
                return None;
            }
            if let Err(error) = RoutePath::from((ProjectRoute(url), root)).0? {
                return Some(Err(error));
            }
            let directory = match DirectoryLookup::try_from((query, root, url)) {
                Ok(DirectoryLookup(directory)) => directory,
                Err(error) => {
                    return Some(Err(ProjectErrorFormatter::from(ProjectStorePlugin)(error)));
                }
            };
            if let Some(directory) = directory {
                return Some(Ok(directory));
            }
            ResolvedRoute::try_from((ProjectRoute(url), root))
                .map(|resolved| resolved.0)
                .transpose()
        })
    }
}

impl<'a, 'w, 's> From<ProjectRegistrations<'a, 'w, 's>> for ProjectCanonicalIdFn<'a> {
    fn from(registrations: ProjectRegistrations<'a, 'w, 's>) -> Self {
        Box::new(move |root: &Path, url: &str| {
            let path = ProjectResolveFn::from(registrations)(url, root)?.ok()?;
            let resolved_root = vmux_path::PathIdentity::resolve(root);
            let id = if RecordLookup::from((registrations.0, resolved_root.as_path(), url))
                .0
                .is_some()
            {
                url.to_string()
            } else {
                let dir = vmux_path::PathIdentity::resolve(&path);
                UrlLookup::from((registrations.0, resolved_root.as_path(), dir.as_path()))
                    .0
                    .unwrap_or_else(|| url.to_string())
            };
            Some(ProjectId(id))
        })
    }
}

impl<'a, 'w, 's> From<ProjectRegistrations<'a, 'w, 's>> for ProjectDetailViewFn<'a> {
    fn from(registrations: ProjectRegistrations<'a, 'w, 's>) -> Self {
        Box::new(move |url: &str, root: &Path, choices: Vec<ProjectEntry>| {
            let path = match ProjectResolveFn::from(registrations)(url, root)? {
                Ok(path) => path,
                Err(error) => return Some(Err(error)),
            };
            let id = ProjectCanonicalIdFn::from(registrations)(root, url)
                .unwrap_or_else(|| ProjectId(url.to_string()));
            let resolved_root = vmux_path::PathIdentity::resolve(root);
            let reg =
                RecordLookup::from((registrations.0, resolved_root.as_path(), id.0.as_str())).0;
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
        })
    }
}
