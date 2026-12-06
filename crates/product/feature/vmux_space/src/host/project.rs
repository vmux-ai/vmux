use bevy::prelude::*;
use vmux_ecs::event::{ProjectRow, ProjectRowKind};
use vmux_ecs::store::StoreAppExt;
use vmux_layout::space::{FocusedSpace, Space, SpaceHierarchy, SpaceId};
use vmux_setting::AppSettings;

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
        if !app.is_plugin_added::<vmux_project::ProjectPlugin>() {
            app.add_plugins(vmux_project::ProjectPlugin);
        }
        if !app.is_plugin_added::<SpaceProjectProjectionPlugin>() {
            app.add_plugins(SpaceProjectProjectionPlugin);
        }
        app.init_resource::<vmux_git::GitRuntime>()
            .register_stored::<ExpandedProjectDirs>()
            .add_plugins((
                ProjectCatalogPlugin,
                ProjectOutlinePlugin,
                ProjectDiscoveryPlugin,
            ));
    }
}

#[derive(bevy::ecs::system::SystemParam)]
pub struct SpaceProjects<'w, 's> {
    settings: Option<Res<'w, AppSettings>>,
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
            let identity = identity.clone();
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
                    .into_path_buf()
                    .to_string_lossy()
                    .into_owned();
            }
            projected.display_path = vmux_path::DisplayPath::project(&identity);
            projected.is_worktree = checkout != &identity;
            candidates.push((Some(identity), projected));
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
        let source = self.active_projects();
        let observed = self.observed_repositories();
        Self::project_catalog(&source, &observed).0
    }

    pub fn active_repository_rows(&self) -> Vec<ProjectRow> {
        let source = self.active_projects();
        let observed = self.observed_repositories();
        Self::project_catalog(&source, &observed).1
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
        let active = self
            .settings
            .as_deref()
            .and_then(|settings| settings.space(space_id))
            .and_then(|space| space.active_dir());
        let mut selected = None;
        if let Some(active) = active {
            let path = std::path::Path::new(active);
            let known = self
                .settings
                .as_deref()
                .and_then(|settings| settings.project(active));
            for (id, record) in &snapshot.projects {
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
            if snapshot.hidden.contains(&id) {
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

    fn rows_of(&self, space_id: &str, space: Option<Entity>) -> Vec<ProjectRow> {
        let listed = self.projects_of(space_id);
        let fallback = ExpandedProjectDirs::default();
        let expanded = space
            .and_then(|space| self.expanded.get(space).ok())
            .unwrap_or(&fallback);
        let mut rows = Vec::new();
        for mut project in listed {
            let open = !project.missing && (project.is_active || expanded.holds(&project.path));
            project.expanded = open;
            let path = project.path.clone();
            let depth = project.depth;
            rows.push(project);
            if open {
                rows.extend(expanded.children_of(std::path::Path::new(&path), depth + 1));
            }
        }
        rows
    }
}
