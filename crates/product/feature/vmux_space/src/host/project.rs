use crate::settings::{SpaceConfig, SpaceKey, SpaceOverrides, SpaceProject};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::event::{ProjectRow, ProjectRowKind};
use vmux_ecs::layout::space::{FocusedSpace, Space, SpaceHierarchy, SpaceId};
use vmux_ecs::store::WorkspaceStoredPlugin;

use super::project_projection::SpaceProjectProjectionPlugin;
use catalog::ProjectCatalogPlugin;
use discovery::{ProjectDiscoveryPlugin, ProjectRepositoryFact, RepositoryScan};
pub use outline::ExpandedProjectDirs;
use outline::ProjectOutlinePlugin;

mod catalog;
mod discovery;
mod outline;
#[cfg(test)]
mod tests;

pub struct SpaceProjectPlugin;

impl Plugin for SpaceProjectPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<vmux_git::GitRuntime>()
            .add_plugins((
                WorkspaceStoredPlugin::<ExpandedProjectDirs>::default(),
                SpaceProjectProjectionPlugin,
                ProjectCatalogPlugin,
                ProjectOutlinePlugin,
                ProjectDiscoveryPlugin,
            ))
            .add_systems(Update, sync_selector_projects);
    }
}

fn sync_selector_projects(
    spaces: Query<(Entity, Option<&vmux_ecs::space::SpaceSelectorProjects>), With<Space>>,
    space_projects: SpaceProjects,
    mut commands: Commands,
) {
    for (entity, existing) in &spaces {
        let rows = space_projects.selector_rows(entity);
        if existing.is_some_and(|current| current.0 == rows) {
            continue;
        }
        commands
            .entity(entity)
            .insert(vmux_ecs::space::SpaceSelectorProjects(rows));
    }
}

#[derive(bevy_ecs::system::SystemParam)]
pub struct SpaceProjects<'w, 's> {
    settings: Option<Res<'w, SpaceConfig>>,
    active_space: FocusedSpace<'w, 's>,
    hierarchy: SpaceHierarchy<'w, 's>,
    space_ids: Query<'w, 's, &'static SpaceId>,
    expanded: Query<'w, 's, &'static ExpandedProjectDirs, With<Space>>,
    repository_facts: Query<'w, 's, &'static ProjectRepositoryFact>,
    project_roots: vmux_ecs::profile::Projects<'w, 's>,
    registrations: vmux_project::Registrations<'w, 's>,
}

impl SpaceProjects<'_, '_> {
    pub fn rows(&self, entity: Entity) -> Vec<ProjectRow> {
        let Some(space) = self.hierarchy.get(entity) else {
            return self.active_rows();
        };
        let Ok(space_id) = self.space_ids.get(space) else {
            return self.active_rows();
        };
        self.rows_of(&space_id.0, Some(space))
    }

    pub fn active_rows(&self) -> Vec<ProjectRow> {
        let Some(space) = self.active_space.entity() else {
            return Vec::new();
        };
        let Some(space_id) = self.active_space.id() else {
            return Vec::new();
        };
        self.rows_of(space_id, Some(space))
    }

    pub fn active_space_id(&self) -> Option<&str> {
        self.active_space.id()
    }

    pub fn active_projects(&self) -> Vec<ProjectRow> {
        let Some(space_id) = self.active_space.id() else {
            return Vec::new();
        };
        self.projects_of(space_id)
    }

    fn observed_repositories(&self) -> RepositoryScan {
        let mut roots = std::collections::BTreeMap::new();
        for fact in &self.repository_facts {
            if let Some(checkout) = &fact.checkout {
                roots.insert(fact.source.to_string_lossy().into_owned(), checkout.clone());
            }
        }
        RepositoryScan { roots }
    }

    fn project_candidates(
        rows: &[ProjectRow],
        scan: &RepositoryScan,
    ) -> Vec<(Option<std::path::PathBuf>, ProjectRow)> {
        let mut candidates = Vec::new();
        for row in rows {
            if row.depth != 0
                || row.kind != ProjectRowKind::Project
                || row.missing
                || std::path::Path::new(&row.path)
                    .components()
                    .any(|component| component.as_os_str() == std::ffi::OsStr::new(".git"))
            {
                continue;
            }
            let Some((checkout, identity)) = scan.roots.get(&row.path) else {
                candidates.push((None, row.clone()));
                continue;
            };
            let mut projected = row.clone();
            if row.identity.is_empty() || row.identity == row.path {
                projected.identity = identity.to_string_lossy().into_owned();
                if row.label
                    == std::path::Path::new(&row.path)
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                {
                    projected.label = identity
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned();
                }
                projected.path = checkout.to_string_lossy().into_owned();
            } else {
                projected.path = vmux_path::PathIdentity::resolve(&row.path)
                    .as_path()
                    .to_string_lossy()
                    .into_owned();
            }
            projected.display_path = vmux_path::DisplayPath::project(identity);
            projected.is_worktree = checkout != identity;
            candidates.push((Some(identity.clone()), projected));
        }
        candidates
    }

    fn project_catalog(
        rows: &[ProjectRow],
        scan: &RepositoryScan,
    ) -> (Vec<ProjectRow>, Vec<ProjectRow>) {
        let candidates = Self::project_candidates(rows, scan);
        let mut projected = Vec::<(Option<std::path::PathBuf>, ProjectRow)>::new();
        for (identity, row) in &candidates {
            if !row.identity.starts_with(vmux_project::ProjectRoute::ROOT)
                && identity.as_ref().is_some_and(|identity| {
                    candidates.iter().any(|(other, _)| {
                        other.as_ref().is_some_and(|other| {
                            identity != other && std::path::Path::new(&row.path).starts_with(other)
                        })
                    })
                })
            {
                continue;
            }
            if let Some((_, held)) = projected.iter_mut().find(|(held, held_row)| {
                if row.identity.starts_with(vmux_project::ProjectRoute::ROOT)
                    && held_row
                        .identity
                        .starts_with(vmux_project::ProjectRoute::ROOT)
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
        let mut out_rows = Vec::new();
        let mut repositories = Vec::new();
        for (identity, row) in projected {
            if identity.is_some() {
                repositories.push(row.clone());
            }
            out_rows.push(row);
        }
        (out_rows, repositories)
    }

    fn expand_layout_rows(roots: &[ProjectRow], source: &[ProjectRow]) -> Vec<ProjectRow> {
        if roots.is_empty() {
            let Some(index) = source
                .iter()
                .position(|row| row.depth == 0 && row.is_active)
            else {
                return Vec::new();
            };
            return source
                .iter()
                .skip(index)
                .take_while(|row| row.depth > 0 || row.is_active)
                .cloned()
                .collect();
        }
        let mut rows = Vec::new();
        for root in roots {
            rows.push(root.clone());
            if !root.is_active {
                continue;
            }
            let root_path = vmux_path::PathIdentity::resolve(&root.path);
            let Some(index) = source.iter().position(|row| {
                row.depth == 0 && vmux_path::PathIdentity::resolve(&row.path) == root_path
            }) else {
                continue;
            };
            rows.extend(
                source
                    .iter()
                    .skip(index + 1)
                    .take_while(|row| row.depth > 0)
                    .cloned(),
            );
        }
        rows
    }

    pub fn active_selector_rows(&self) -> Vec<ProjectRow> {
        Self::project_catalog(&self.active_projects(), &self.observed_repositories()).0
    }

    pub fn active_repository_rows(&self) -> Vec<ProjectRow> {
        Self::project_catalog(&self.active_projects(), &self.observed_repositories()).1
    }

    pub fn selector_rows(&self, entity: Entity) -> Vec<ProjectRow> {
        let source = match self
            .hierarchy
            .get(entity)
            .and_then(|space| self.space_ids.get(space).ok())
        {
            Some(space_id) => self.projects_of(&space_id.0),
            None => self.active_projects(),
        };
        let observed = self.observed_repositories();
        Self::project_catalog(&source, &observed).0
    }

    pub fn layout_rows(&self) -> Vec<ProjectRow> {
        let source = self.active_rows();
        let roots = self.active_selector_rows();
        Self::expand_layout_rows(&roots, &source)
    }

    fn projects_of(&self, space_id: &str) -> Vec<ProjectRow> {
        let Ok(root) = self.project_roots.path() else {
            return Vec::new();
        };
        if self.registrations.ready(root) != Ok(true) {
            return Vec::new();
        }
        let snapshot = self.registrations.snapshot(root);
        let cfg = self.settings.as_deref();
        let space = cfg.and_then(|s| SpaceKey(space_id.to_string()).find_in(&s.spaces));
        let active = space.and_then(SpaceOverrides::active_dir);
        let known = active
            .zip(cfg)
            .and_then(|(d, s)| SpaceProject::find_in(&s.spaces, &s.projects, d));
        SpaceProjectFilter::from_space(space, &snapshot).build_rows(snapshot, active, known)
    }

    fn rows_of(&self, space_id: &str, space: Option<Entity>) -> Vec<ProjectRow> {
        let expanded = space.and_then(|space| self.expanded.get(space).ok());
        outline::ProjectOutline(expanded).expand_rows(self.projects_of(space_id))
    }
}

struct SpaceProjectFilter<'a>(Option<&'a [SpaceProject]>);

impl<'a> SpaceProjectFilter<'a> {
    fn from_space(space: Option<&'a SpaceOverrides>, snapshot: &vmux_project::Snapshot) -> Self {
        let projects = space
            .map(|s| s.projects.as_slice())
            .filter(|p| !p.is_empty())
            .filter(|projects| {
                snapshot.projects.iter().any(|(id, record)| {
                    !snapshot.hidden.contains(id) && Self::matches(projects, id, &record.directory)
                })
            });
        Self(projects)
    }

    fn matches(projects: &[SpaceProject], id: &str, directory: &std::path::Path) -> bool {
        let resolved_dir = vmux_path::PathIdentity::resolve(directory);
        projects.iter().any(|project| {
            (!project.id.is_empty() && project.id == id)
                || std::path::Path::new(&project.path) == directory
                || vmux_path::PathIdentity::resolve(&project.path) == resolved_dir
        })
    }

    fn allows(&self, id: &str, directory: &std::path::Path) -> bool {
        let Some(projects) = self.0 else {
            return true;
        };
        Self::matches(projects, id, directory)
    }

    fn build_rows(
        &self,
        snapshot: vmux_project::Snapshot,
        active: Option<&str>,
        known: Option<&SpaceProject>,
    ) -> Vec<ProjectRow> {
        let mut selected = None;
        if let Some(active) = active {
            let path = std::path::Path::new(active);
            for (id, record) in &snapshot.projects {
                if !self.allows(id, &record.directory) {
                    continue;
                }
                if path.starts_with(&record.directory)
                    || known
                        .is_some_and(|known| std::path::Path::new(&known.path) == record.directory)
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
            if snapshot.hidden.contains(&id) || !self.allows(&id, &record.directory) {
                continue;
            }
            let is_active = selected
                .as_ref()
                .is_some_and(|(selected, _)| selected == &id);
            let path = if is_active {
                active.unwrap().to_string()
            } else {
                record.directory.to_string_lossy().into_owned()
            };
            rows.push(ProjectRow {
                path,
                identity: id,
                label: record.name,
                display_path: record
                    .repository
                    .unwrap_or_else(|| vmux_path::DisplayPath::project(&record.directory)),
                is_active,
                kind: ProjectRowKind::Project,
                ..Default::default()
            });
        }
        rows.sort_by_key(|row| row.label.to_lowercase());
        rows
    }
}
