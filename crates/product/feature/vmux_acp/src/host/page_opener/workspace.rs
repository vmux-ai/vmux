use std::path::{Path, PathBuf};

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_contract::session::Route;
use vmux_contract::space::{SpaceWorkspaces, WorkspaceCwd};
use vmux_contract::terminal::TerminalLaunch;
use vmux_ecs::launcher::StartInlineTransition;
use vmux_ecs::layout::space::FocusedSpace;
use vmux_ecs::layout::tab::{Tab, TabWorkspace};
use vmux_ecs::{GlobalStartupDir, PageNavigation, PageOpenTask};
use vmux_profile::{ProjectsRootFilter, ProjectsRootQuery};

#[derive(SystemParam)]
pub(in crate::host) struct AgentPageOpenWorkspace<'w, 's> {
    active_space: FocusedSpace<'w, 's>,
    hierarchy: vmux_ecs::layout::space::SpaceHierarchy<'w, 's>,
    space_workspaces: Query<'w, 's, &'static SpaceWorkspaces>,
    global_startup_dir: Query<'w, 's, &'static GlobalStartupDir>,
    tabs: Query<'w, 's, &'static mut Tab>,
    workspaces: Query<'w, 's, &'static mut TabWorkspace>,
    child_of: Query<'w, 's, &'static ChildOf>,
    launches: Query<'w, 's, &'static TerminalLaunch>,
    projects: Query<'w, 's, ProjectsRootQuery, ProjectsRootFilter>,
    transitions: Query<'w, 's, &'static StartInlineTransition>,
    navigations: Query<'w, 's, &'static PageNavigation>,
}

impl AgentPageOpenWorkspace<'_, '_> {
    pub(in crate::host) fn matches_navigation(&self, task: &PageOpenTask) -> bool {
        self.navigations
            .get(task.stack)
            .is_ok_and(|nav| vmux_ecs::PageNavigationOps(*nav).matches(task.id))
    }

    pub(in crate::host) fn transition_webview(&self, task: &PageOpenTask) -> Option<Entity> {
        self.transitions
            .get(task.stack)
            .ok()
            .map(|transition| transition.webview)
            .filter(|_| {
                vmux_api::VmuxRoute::parse(&task.url)
                    .is_some_and(|route| route.supports_inline_transition())
            })
    }

    pub(in crate::host) fn startup_dir(&self, entity: Entity) -> Option<PathBuf> {
        let space_id = self
            .hierarchy
            .id(entity)
            .or_else(|| self.active_space.id().map(str::to_string))?;
        WorkspaceCwd::startup_dir(
            self.space_workspaces.iter().next(),
            self.global_startup_dir.iter().next(),
            &space_id,
        )
    }

    fn tab(&self, entity: Entity) -> Option<(Entity, Option<String>)> {
        let mut current = entity;
        loop {
            if let Ok(tab) = self.tabs.get(current) {
                return Some((current, tab.startup_dir.clone()));
            }
            current = self.child_of.get(current).ok()?.parent();
        }
    }

    pub(in crate::host) fn default_cwd(
        &self,
        task: &PageOpenTask,
        restoring: bool,
        route: &Route,
    ) -> Result<PathBuf, String> {
        if matches!(
            route,
            Route::Manager | Route::Provider { .. } | Route::Setup
        ) {
            return Ok(PathBuf::new());
        }
        if restoring && let Ok(launch) = self.launches.get(task.stack) {
            return Ok(PathBuf::from(&launch.cwd));
        }
        let tab = self.tab(task.stack);
        let dir = tab.as_ref().and_then(|(_, d)| d.as_deref());
        if let Some(path) = WorkspaceCwd::from_tab(dir).map_err(|e| e.to_string())? {
            return Ok(path);
        }
        if let Some(startup) = self.startup_dir(task.stack) {
            return Ok(startup);
        }
        self.projects
            .single()
            .map_err(vmux_profile::ProjectsRootError::from)
            .and_then(|item| item.path())
            .map(Path::to_path_buf)
            .map_err(|e| e.to_string())
    }

    pub(in crate::host) fn bind(&mut self, stack: Entity, cwd: &Path, commands: &mut Commands) {
        let Some((tab_entity, _)) = self.tab(stack) else {
            return;
        };
        let cwd = cwd.to_string_lossy().into_owned();
        if let Ok(mut tab) = self.tabs.get_mut(tab_entity) {
            tab.startup_dir = Some(cwd.clone());
        }
        if let Ok(mut workspace) = self.workspaces.get_mut(tab_entity) {
            workspace.project_dir.clone_from(&cwd);
        } else {
            commands
                .entity(tab_entity)
                .insert(TabWorkspace { project_dir: cwd });
        }
    }
}
