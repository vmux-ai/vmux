use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_log::prelude::*;
use bevy_time::prelude::*;
use vmux_api::protocol::ProcessId;
use vmux_contract::StackCommandSet;
use vmux_contract::layout::TerminalLayoutSpawnRequest;
use vmux_contract::layout::space::{FocusedSpace, SpaceHierarchy};
use vmux_contract::layout::stack::Stack;
use vmux_contract::layout::tab::TabHierarchy;
use vmux_contract::space::{BOOTSTRAP_SPACE_ID, SpaceWorkspaces, WorkspaceCwd};
use vmux_contract::store::PageRestore;
use vmux_contract::{GlobalStartupDir, PageOpenError, PageOpenHandled, PageOpenTask};
use vmux_ecs::{KeyboardOwner, PageMetadata, PageOpenSet};
use vmux_flex::Visibility;
use vmux_transport::ServicePersistent;

use crate::settings::TerminalSettings;

use super::TerminalPlugin;
use super::bundles::{ReattachedTerminalBundle, SavedTerminalProcess, TerminalBundle};
use crate::launch::TerminalLaunch;
use crate::pid;

#[cfg(test)]
mod tests;

pub(super) struct TerminalOpeningPlugin;

impl Plugin for TerminalOpeningPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            handle_page_open.in_set(PageOpenSet::HandleKnownPages),
        )
        .add_systems(
            Update,
            spawn_layout_requested_content.after(StackCommandSet),
        );
    }
}

fn spawn_layout_requested_content(
    mut reader: PopulatedMessageReader<TerminalLayoutSpawnRequest>,
    settings: Query<&TerminalSettings>,
    space_workspaces: Query<&SpaceWorkspaces>,
    global_startup_dir: Query<&GlobalStartupDir>,
    active_space: FocusedSpace,
    space_hierarchy: SpaceHierarchy,
    tabs: TabHierarchy,
    mut commands: Commands,
) {
    let Ok(settings) = settings.single() else {
        return;
    };
    for request in reader.read() {
        let space_id = space_hierarchy
            .id(request.stack)
            .or_else(|| active_space.id().map(str::to_string))
            .unwrap_or_else(|| BOOTSTRAP_SPACE_ID.to_string());
        let tab_dir = tabs.startup_dir(request.stack);
        let Ok(cwd) = WorkspaceCwd::workspace_dir(
            space_workspaces.iter().next(),
            global_startup_dir.iter().next(),
            &space_id,
            tab_dir.as_deref(),
        ) else {
            continue;
        };
        let terminal = commands
            .spawn((
                TerminalBundle::with_cwd(settings, cwd.as_deref()),
                ChildOf(request.stack),
            ))
            .id();
        commands.entity(terminal).insert(KeyboardOwner);
    }
}

type PendingPageOpen = (Without<PageOpenHandled>, Without<PageOpenError>);

#[derive(bevy_ecs::system::SystemParam)]
struct PageOpenDirectory<'w, 's> {
    saved_launches: Query<'w, 's, &'static TerminalLaunch, With<Stack>>,
    saved_processes: Query<'w, 's, &'static SavedTerminalProcess, With<Stack>>,
    persistent_service: Query<'w, 's, (), With<ServicePersistent>>,
    pid_indexes: Query<'w, 's, &'static pid::PidToEntity>,
    tabs: TabHierarchy<'w, 's>,
    settings: Query<'w, 's, &'static TerminalSettings>,
    space_workspaces: Query<'w, 's, &'static SpaceWorkspaces>,
    global_startup_dir: Query<'w, 's, &'static GlobalStartupDir>,
    active_space: FocusedSpace<'w, 's>,
    space_hierarchy: SpaceHierarchy<'w, 's>,
}

impl PageOpenDirectory<'_, '_> {
    fn find_by_pid(&self, target: u32) -> Option<Entity> {
        for index in &self.pid_indexes {
            if let Some(terminal) = index.by_pid.get(&target).copied() {
                return Some(terminal);
            }
        }
        None
    }

    fn saved_process(&self, stack: Entity, restoring: bool) -> Option<ProcessId> {
        if !restoring || self.persistent_service.is_empty() {
            return None;
        }
        self.saved_processes
            .get(stack)
            .ok()
            .and_then(|saved| saved.process_id.parse().ok())
    }

    fn reattach_launch(
        &self,
        saved_launch: Option<TerminalLaunch>,
        cwd: Option<&std::path::Path>,
    ) -> TerminalLaunch {
        saved_launch.unwrap_or_else(|| {
            let default_settings = TerminalSettings::default();
            let settings = self.settings.iter().next().unwrap_or(&default_settings);
            TerminalLaunch {
                command: TerminalBundle::default_shell(settings),
                args: Vec::new(),
                cwd: cwd
                    .filter(|dir| !dir.to_string_lossy().contains("://"))
                    .map(|dir| dir.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                env: Vec::new(),
            }
        })
    }

    fn select(
        &self,
        task: &PageOpenTask,
        restoring: bool,
        parsed: &url::Url,
    ) -> Result<(Option<TerminalLaunch>, Option<PathBuf>, String), String> {
        let space_id = self
            .space_hierarchy
            .id(task.stack)
            .or_else(|| self.active_space.id().map(str::to_string))
            .unwrap_or_else(|| BOOTSTRAP_SPACE_ID.to_string());
        let saved_launch = restoring
            .then(|| self.saved_launches.get(task.stack).ok())
            .flatten()
            .cloned();
        let cwd_param = parsed
            .query_pairs()
            .find(|(key, _)| key == "cwd")
            .map(|(_, value)| value.into_owned());
        let cwd = if let Some(launch) = saved_launch.as_ref() {
            Some(PathBuf::from(&launch.cwd))
        } else if let Some(cwd) = cwd_param.as_deref() {
            Option::from(WorkspaceCwd::try_from(cwd).map_err(|e| e.to_string())?)
        } else {
            let tab_dir = self.tabs.startup_dir(task.stack);
            WorkspaceCwd::workspace_dir(
                self.space_workspaces.iter().next(),
                self.global_startup_dir.iter().next(),
                &space_id,
                tab_dir.as_deref(),
            )
            .map_err(|e| e.to_string())?
        };
        let title = match cwd.as_deref() {
            Some(dir) => match dir
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|n| !n.is_empty())
            {
                Some(name) => format!("Terminal ({name})"),
                None => format!("Terminal ({})", vmux_path::DisplayPath::project(dir)),
            },
            None => "Terminal".to_string(),
        };
        Ok((saved_launch, cwd, title))
    }
}

fn handle_page_open(
    tasks: Query<(Entity, &PageOpenTask, Has<PageRestore>), PendingPageOpen>,
    navigations: Query<&vmux_contract::PageNavigation>,
    restored_stacks: Query<(), (With<Stack>, With<PageRestore>)>,
    children: Query<&Children>,
    directories: PageOpenDirectory,
    time: Res<Time>,
    mut commands: Commands,
    mut renderers: vmux_contract::layout::surface::RendererPool,
) {
    for (entity, task, restoring_task) in &tasks {
        if !navigations
            .get(task.stack)
            .is_ok_and(|navigation| navigation.0 == task.id)
        {
            continue;
        }
        let restoring = restoring_task || restored_stacks.contains(task.stack);
        if task.url != TerminalPlugin::url().trim_end_matches('/')
            && !task.url.starts_with(TerminalPlugin::url())
        {
            continue;
        }
        let parsed = match url::Url::parse(&task.url) {
            Ok(parsed) => parsed,
            Err(error) => {
                commands.entity(entity).insert(PageOpenError {
                    message: format!("invalid terminal URL '{}': {error}", task.url),
                });
                continue;
            }
        };
        let path = parsed.path().trim_start_matches('/');
        if !path.is_empty() && !restoring {
            let Ok(pid) = path.parse::<u32>() else {
                commands.entity(entity).insert(PageOpenError {
                    message: format!("malformed terminal URL '{}'", task.url),
                });
                continue;
            };
            if let Some(terminal) = directories.find_by_pid(pid) {
                commands.trigger(vmux_ecs::ActivateRequest { entity: terminal });
                commands.entity(entity).insert(PageOpenHandled);
                continue;
            }
            warn!("no terminal pane for pid {pid}; spawning new");
        }
        let (saved_launch, cwd, title) = match directories.select(task, restoring, &parsed) {
            Ok(selected) => selected,
            Err(message) => {
                commands.entity(entity).insert(PageOpenError { message });
                continue;
            }
        };
        let previous = children
            .get(task.stack)
            .map(|children| children.iter().collect::<Vec<_>>())
            .unwrap_or_default();
        for surface in &previous {
            commands
                .entity(*surface)
                .try_insert(vmux_contract::layout::surface::SurfaceBlocked);
        }
        let handoff = vmux_contract::layout::surface::SurfaceHandoff::from((
            previous,
            task.id,
            0,
            time.elapsed(),
        ));
        let terminal = renderers
            .take(TerminalPlugin::url(), entity)
            .unwrap_or_else(|| commands.spawn_empty().id());
        if let Some(saved_pid) = directories.saved_process(task.stack, restoring) {
            let launch = directories.reattach_launch(saved_launch, cwd.as_deref());
            commands.entity(terminal).insert((
                ReattachedTerminalBundle::new(saved_pid),
                handoff,
                ChildOf(task.stack),
                launch,
            ));
        } else {
            let default_settings = TerminalSettings::default();
            let settings = directories
                .settings
                .iter()
                .next()
                .unwrap_or(&default_settings);
            commands.entity(terminal).insert((
                TerminalBundle::with_cwd(settings, cwd.as_deref()),
                handoff,
                ChildOf(task.stack),
            ));
            if let Some(launch) = saved_launch {
                commands.entity(terminal).insert(launch);
            }
        }
        commands.entity(terminal).insert((
            KeyboardOwner,
            Visibility::Hidden,
            PageMetadata {
                url: TerminalPlugin::url().to_string(),
                title,
                bg_color: None,
                ..Default::default()
            },
        ));
        commands.entity(entity).insert(PageOpenHandled);
    }
}
