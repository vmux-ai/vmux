use std::env;
use std::path::PathBuf;

use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryFilter;
use bevy_ecs::relationship::Relationship;
use bevy_ecs::system::SystemParam;
use bevy_reflect::Reflect;
use vmux_flex::prelude::*;
use vmux_path::{LexicalPath, PathIdentity};

pub use crate::workspace::{TabWorkspace, TabWorktree, TabWorktreeUnavailable};

use super::space::{EffectiveStartupDir, SpaceHierarchy};

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layer {
    Current,
    Incoming,
    Retained,
    #[default]
    Hidden,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub struct Retiring;

#[derive(Component, Reflect, Default)]
#[reflect(Component)]
#[type_path = "vmux_desktop::layout::tab"]
#[require(Layer)]
pub struct Tab {
    pub name: String,
    pub startup_dir: Option<String>,
}

#[derive(QueryFilter)]
pub struct LiveTab {
    _tab: With<Tab>,
    _not_retiring: Without<Retiring>,
}

#[derive(Bundle)]
pub struct TabBundle {
    pub tab: Tab,
    pub visibility: Visibility,
    pub node: Node,
}

impl Default for TabBundle {
    fn default() -> Self {
        Self {
            tab: Tab::default(),
            visibility: Visibility::default(),
            node: Node {
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                top: Val::Px(0.0),
                bottom: Val::Px(0.0),
                ..Default::default()
            },
        }
    }
}

#[derive(Component, Reflect, Default)]
#[reflect(Component)]
#[type_path = "vmux_desktop::layout::tab"]
pub struct TabDirDecided;

#[derive(Component, Reflect, Default, Clone, Copy, Debug, PartialEq, Eq)]
#[reflect(Component)]
#[type_path = "vmux_desktop::layout::tab"]
pub struct TabCustomName;

#[derive(SystemParam)]
pub struct TabHierarchy<'w, 's> {
    child_of: Query<'w, 's, &'static ChildOf>,
    children: Query<'w, 's, &'static Children>,
    tabs: Query<'w, 's, &'static Tab, Without<Retiring>>,
}

impl TabHierarchy<'_, '_> {
    pub fn entity(&self, entity: Entity) -> Option<Entity> {
        let mut current = entity;
        loop {
            if self.tabs.contains(current) {
                return Some(current);
            }
            current = self.child_of.get(current).ok()?.parent();
        }
    }

    pub fn startup_dir(&self, entity: Entity) -> Option<String> {
        let tab = self.entity(entity)?;
        self.tabs.get(tab).ok()?.startup_dir.clone()
    }

    pub fn siblings(&self, active: Entity) -> Vec<Entity> {
        let Ok(child_of) = self.child_of.get(active) else {
            return vec![active];
        };
        let Ok(children) = self.children.get(child_of.get()) else {
            return vec![active];
        };
        children
            .iter()
            .filter(|entity| self.tabs.contains(*entity))
            .collect()
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct PendingWorkspaceSelection {
    pub project_dir: String,
    pub branch: String,
    pub revision: u64,
}

impl From<(String, String, u64)> for PendingWorkspaceSelection {
    fn from((project_dir, branch, revision): (String, String, u64)) -> Self {
        Self {
            project_dir: String::from(ProjectDirPath(&project_dir)),
            branch: branch.trim().to_string(),
            revision,
        }
    }
}

#[derive(Clone, Copy)]
pub struct ProjectDirPath<'a>(pub &'a str);

impl From<ProjectDirPath<'_>> for String {
    fn from(path: ProjectDirPath<'_>) -> Self {
        let project_dir = path.0.trim();
        if project_dir.is_empty() {
            return String::new();
        }
        PathBuf::from(PathIdentity::from(LexicalPath(project_dir.as_ref())))
            .to_string_lossy()
            .into_owned()
    }
}

#[derive(SystemParam)]
pub struct Context<'w, 's> {
    tabs: TabHierarchy<'w, 's>,
    hierarchy: SpaceHierarchy<'w, 's>,
    spaces: Query<'w, 's, &'static EffectiveStartupDir>,
    workspaces: Query<'w, 's, (Option<&'static TabWorkspace>, Option<&'static TabWorktree>)>,
}

impl Context<'_, '_> {
    pub fn tab(&self, entity: Entity) -> Option<Entity> {
        self.tabs.entity(entity)
    }

    pub fn directory(&self, entity: Entity) -> Option<PathBuf> {
        let startup = self
            .tabs
            .startup_dir(entity)
            .filter(|directory| !directory.is_empty());
        if let Some(directory) = startup.as_ref()
            && directory != "/"
        {
            return Some(PathBuf::from(directory));
        }
        if let Some(tab) = self.tabs.entity(entity)
            && let Ok((workspace, worktree)) = self.workspaces.get(tab)
        {
            if let Some(worktree) = worktree
                && !worktree.checkout_dir.is_empty()
            {
                return Some(PathBuf::from(&worktree.checkout_dir));
            }
            if let Some(workspace) = workspace
                && !workspace.project_dir.is_empty()
            {
                return Some(PathBuf::from(&workspace.project_dir));
            }
        }
        self.hierarchy
            .get(entity)
            .and_then(|space| self.spaces.get(space).ok())
            .and_then(|directory| directory.0.clone())
            .or_else(|| startup.map(PathBuf::from))
            .or_else(|| env::current_dir().ok())
    }

    pub fn project_directory(&self, entity: Entity) -> Option<PathBuf> {
        if let Some(tab) = self.tabs.entity(entity)
            && let Ok((workspace, worktree)) = self.workspaces.get(tab)
        {
            if let Some(workspace) = workspace
                && !workspace.project_dir.is_empty()
            {
                return Some(PathBuf::from(&workspace.project_dir));
            }
            if let Some(worktree) = worktree
                && !worktree.repo_root.is_empty()
            {
                return Some(PathBuf::from(&worktree.repo_root));
            }
        }
        None
    }
}
