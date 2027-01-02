use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ApplyDeferred;
use vmux_contract::event::{ProjectRow, ProjectRowKind};
use vmux_contract::layout::space::{Space, SpaceId};
use vmux_contract::space::SpaceSelectorProjects;
use vmux_contract::store::WorkspaceStoredPlugin;
use vmux_git::Runtime;
use vmux_path::{DisplayPath, PathIdentity};
use vmux_profile::{ProjectsRootFilter, ProjectsRootQuery};
use vmux_project::{RegistrationData, RegistrationFilter, RootReady, Snapshot};

use super::project_projection::SpaceProjectProjectionPlugin;
use crate::settings::{SpaceConfig, SpaceKey, SpaceOverrides, SpaceProject};
use catalog::ProjectCatalogPlugin;
use discovery::{ProjectDiscoveryPlugin, ProjectRepositoryFact, ProjectScanSet, RepositoryRoots};
pub use outline::ExpandedProjectDirs;
use outline::{ProjectOutline, ProjectOutlinePlugin};

mod catalog;
mod discovery;
mod outline;
#[cfg(test)]
mod tests;

const PROJECTS_ROOT: &str = "vmux://projects/";

pub struct SpaceProjectPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct ProjectCatalogSet;

impl Plugin for SpaceProjectPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Runtime>()
            .add_plugins((
                WorkspaceStoredPlugin::<ExpandedProjectDirs>::default(),
                SpaceProjectProjectionPlugin,
                ProjectCatalogPlugin,
                ProjectOutlinePlugin,
                ProjectDiscoveryPlugin,
            ))
            .add_systems(
                Update,
                (sync_catalog, ApplyDeferred, sync_layout)
                    .chain()
                    .after(ProjectScanSet)
                    .in_set(ProjectCatalogSet),
            );
    }
}

#[derive(Component, Default, Clone, Debug, PartialEq, Eq)]
struct SpaceBaseProjects(Vec<ProjectRow>);

#[derive(Component, Default, Clone, Debug, PartialEq, Eq)]
pub(super) struct SpaceProjectCatalog {
    pub(super) selector: Vec<ProjectRow>,
    pub(super) repositories: Vec<ProjectRow>,
}

#[derive(Component, Default, Clone, Debug, PartialEq, Eq)]
pub(super) struct SpaceLayoutProjects(pub(super) Vec<ProjectRow>);

impl From<(&[ProjectRow], &RepositoryRoots)> for SpaceProjectCatalog {
    fn from((rows, scan): (&[ProjectRow], &RepositoryRoots)) -> Self {
        let mut candidates = Vec::<(Option<PathBuf>, ProjectRow)>::new();
        for row in rows {
            let path = Path::new(&row.path);
            if row.depth != 0
                || row.kind != ProjectRowKind::Project
                || row.missing
                || path.components().any(|c| c.as_os_str() == ".git")
            {
                continue;
            }
            let Some((checkout, identity)) = scan.get(&row.path) else {
                candidates.push((None, row.clone()));
                continue;
            };
            let mut projected = row.clone();
            if row.identity.is_empty() || row.identity == row.path {
                projected.identity = identity.to_string_lossy().into_owned();
                if row.label == path.file_name().unwrap_or_default().to_string_lossy() {
                    projected.label = identity
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned();
                }
                projected.path = checkout.to_string_lossy().into_owned();
            } else {
                projected.path = PathIdentity::from(&row.path)
                    .as_path()
                    .to_string_lossy()
                    .into_owned();
            }
            projected.display_path = DisplayPath::from(identity).0;
            projected.is_worktree = checkout != identity;
            candidates.push((Some(identity.clone()), projected));
        }
        let mut projected = Vec::<(Option<PathBuf>, ProjectRow)>::new();
        for (identity, row) in &candidates {
            if !row.identity.starts_with(PROJECTS_ROOT)
                && identity.as_ref().is_some_and(|identity| {
                    candidates.iter().any(|(other, _)| {
                        other.as_ref().is_some_and(|other| {
                            identity != other && Path::new(&row.path).starts_with(other)
                        })
                    })
                })
            {
                continue;
            }
            if let Some((_, held)) = projected.iter_mut().find(|(held, held_row)| {
                if row.identity.starts_with(PROJECTS_ROOT)
                    && held_row.identity.starts_with(PROJECTS_ROOT)
                {
                    return held_row.identity == row.identity;
                }
                match (held, identity) {
                    (Some(held), Some(identity)) => held == identity,
                    (None, None) => held_row.path == row.path,
                    _ => false,
                }
            }) {
                if row.is_active && !held.is_active {
                    held.clone_from(row);
                }
                continue;
            }
            projected.push((identity.clone(), row.clone()));
        }
        let mut selector = Vec::new();
        let mut repositories = Vec::new();
        for (identity, row) in projected {
            if identity.is_some() {
                repositories.push(row.clone());
            }
            selector.push(row);
        }
        Self {
            selector,
            repositories,
        }
    }
}

impl From<(&[ProjectRow], &[ProjectRow])> for SpaceLayoutProjects {
    fn from((roots, source): (&[ProjectRow], &[ProjectRow])) -> Self {
        if roots.is_empty() {
            let Some(index) = source
                .iter()
                .position(|row| row.depth == 0 && row.is_active)
            else {
                return Self(Vec::new());
            };
            return Self(
                source
                    .iter()
                    .skip(index)
                    .take_while(|row| row.depth > 0 || row.is_active)
                    .cloned()
                    .collect(),
            );
        }
        let mut rows = Vec::new();
        for root in roots {
            let root_path = PathIdentity::from(&root.path);
            let Some(index) = source
                .iter()
                .position(|row| row.depth == 0 && PathIdentity::from(&row.path) == root_path)
            else {
                rows.push(root.clone());
                continue;
            };
            let mut root_row = root.clone();
            root_row.expanded = source[index].expanded;
            rows.push(root_row);
            if !root.is_active {
                continue;
            }
            rows.extend(
                source
                    .iter()
                    .skip(index + 1)
                    .take_while(|row| row.depth > 0)
                    .cloned(),
            );
        }
        Self(rows)
    }
}

fn sync_catalog(
    spaces: Query<
        (
            Entity,
            &SpaceId,
            Option<&SpaceBaseProjects>,
            Option<&SpaceSelectorProjects>,
            Option<&SpaceProjectCatalog>,
        ),
        With<Space>,
    >,
    settings: Query<&SpaceConfig>,
    repository_facts: Query<&ProjectRepositoryFact>,
    project_roots: Query<ProjectsRootQuery, ProjectsRootFilter>,
    registrations: Query<RegistrationData, RegistrationFilter>,
    mut commands: Commands,
) {
    let root = project_roots
        .single()
        .ok()
        .and_then(|p| <&Path>::try_from(p).ok());
    let ready_root =
        root.filter(|root| RootReady::try_from((&registrations, *root)) == Ok(RootReady(true)));
    let mut observed = BTreeMap::new();
    for fact in &repository_facts {
        if let Some(checkout) = &fact.checkout {
            observed.insert(fact.source.to_string_lossy().into_owned(), checkout.clone());
        }
    }
    let cfg = settings.iter().next();
    for (entity, space_id, current_base, current_selector, current_catalog) in &spaces {
        let base_rows = match ready_root {
            Some(root) => {
                let snapshot = Snapshot::from((&registrations, root));
                let space = cfg.and_then(|s| {
                    SpaceKey::try_from((&SpaceKey(space_id.0.clone()), &s.spaces))
                        .ok()
                        .and_then(|key| s.spaces.get(&key.0))
                });
                let active = space.and_then(Option::<&str>::from);
                let known = active.zip(cfg).and_then(|(d, s)| {
                    s.projects
                        .iter()
                        .chain(s.spaces.values().flat_map(|space| &space.projects))
                        .find(|p| p.path == d || p.as_ref() == d || p.id == d)
                });
                SpaceBaseProjects::from((space, snapshot, active, known)).0
            }
            None => Vec::new(),
        };
        let catalog = SpaceProjectCatalog::from((base_rows.as_slice(), &observed));
        if !current_base.is_some_and(|current| current.0 == base_rows) {
            commands.entity(entity).insert(SpaceBaseProjects(base_rows));
        }
        if !current_selector.is_some_and(|current| current.0 == catalog.selector) {
            commands
                .entity(entity)
                .insert(SpaceSelectorProjects(catalog.selector.clone()));
        }
        if !current_catalog.is_some_and(|current| current == &catalog) {
            commands.entity(entity).insert(catalog);
        }
    }
}

fn sync_layout(
    spaces: Query<
        (
            Entity,
            &SpaceBaseProjects,
            &SpaceProjectCatalog,
            Option<&ExpandedProjectDirs>,
            Option<&SpaceLayoutProjects>,
        ),
        With<Space>,
    >,
    mut commands: Commands,
) {
    for (entity, base, catalog, expanded, current_layout) in &spaces {
        let expanded_dirs = expanded.map_or(&[][..], |dirs| dirs.0.as_slice());
        let expanded_rows = Vec::<ProjectRow>::from(ProjectOutline(expanded_dirs, base.0.clone()));
        let layout =
            SpaceLayoutProjects::from((catalog.selector.as_slice(), expanded_rows.as_slice()));
        if !current_layout.is_some_and(|current| current == &layout) {
            commands.entity(entity).insert(layout);
        }
    }
}

impl
    From<(
        Option<&SpaceOverrides>,
        Snapshot,
        Option<&str>,
        Option<&SpaceProject>,
    )> for SpaceBaseProjects
{
    fn from(
        (space, snapshot, active, known): (
            Option<&SpaceOverrides>,
            Snapshot,
            Option<&str>,
            Option<&SpaceProject>,
        ),
    ) -> Self {
        let projects = space
            .map(|s| s.projects.as_slice())
            .filter(|p| !p.is_empty())
            .filter(|projects| {
                snapshot.projects.iter().any(|(id, record)| {
                    if snapshot.hidden.contains(id) {
                        return false;
                    }
                    let resolved_dir = PathIdentity::from(&record.directory);
                    projects.iter().any(|project| {
                        (!project.id.is_empty() && project.id == *id)
                            || Path::new(&project.path) == record.directory
                            || PathIdentity::from(&project.path) == resolved_dir
                    })
                })
            });
        let mut selected = None;
        if let Some(active) = active {
            let path = Path::new(active);
            for (id, record) in &snapshot.projects {
                let allowed = projects.is_none_or(|projects| {
                    let resolved_dir = PathIdentity::from(&record.directory);
                    projects.iter().any(|project| {
                        (!project.id.is_empty() && project.id == *id)
                            || Path::new(&project.path) == record.directory
                            || PathIdentity::from(&project.path) == resolved_dir
                    })
                });
                if !allowed {
                    continue;
                }
                if path.starts_with(&record.directory)
                    || known.is_some_and(|known| Path::new(&known.path) == record.directory)
                {
                    let depth = record.directory.components().count();
                    if selected
                        .as_ref()
                        .is_none_or(|(_, previous)| depth > *previous)
                    {
                        selected = Some((id.clone(), depth));
                    }
                }
            }
        }
        let mut rows = Vec::new();
        for (id, record) in snapshot.projects {
            let allowed = projects.is_none_or(|projects| {
                let resolved_dir = PathIdentity::from(&record.directory);
                projects.iter().any(|project| {
                    (!project.id.is_empty() && project.id == id)
                        || Path::new(&project.path) == record.directory
                        || PathIdentity::from(&project.path) == resolved_dir
                })
            });
            if snapshot.hidden.contains(&id) || !allowed {
                continue;
            }
            let is_active = selected
                .as_ref()
                .is_some_and(|(selected, _)| selected == &id);
            let path = match active {
                Some(active) if is_active => active.to_string(),
                _ => record.directory.to_string_lossy().into_owned(),
            };
            rows.push(ProjectRow {
                path,
                identity: id,
                label: record.name,
                display_path: record
                    .repository
                    .unwrap_or_else(|| DisplayPath::from(&record.directory).0),
                is_active,
                kind: ProjectRowKind::Project,
                ..Default::default()
            });
        }
        rows.sort_by_key(|row| row.label.to_lowercase());
        Self(rows)
    }
}
