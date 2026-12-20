use std::path::PathBuf;

use bevy::prelude::*;
use vmux_api::protocol::ProcessId;
use vmux_ecs::service::ServicePersistent;
use vmux_ecs::store::PageRestore;
use vmux_ecs::{
    KeyboardOwner, PageMetadata, PageOpenError, PageOpenHandled, PageOpenSet, PageOpenTask,
};
use vmux_flex::Visibility;
use vmux_layout::TerminalLayoutSpawnRequest;
use vmux_layout::space::{FocusedSpace, SpaceHierarchy};
use vmux_layout::stack::Stack;
use vmux_layout::tab::TabHierarchy;
use vmux_space::SpaceConfigRead;
use vmux_space::model::BOOTSTRAP_SPACE_ID;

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
            spawn_layout_requested_content.after(vmux_layout::stack::StackCommandSet),
        );
    }
}

fn spawn_layout_requested_content(
    mut reader: MessageReader<TerminalLayoutSpawnRequest>,
    settings: Res<TerminalSettings>,
    spaces: SpaceConfigRead,
    active_space: FocusedSpace,
    space_hierarchy: SpaceHierarchy,
    tabs: TabHierarchy,
    mut commands: Commands,
) {
    for request in reader.read() {
        let space_id = space_hierarchy
            .id(request.stack)
            .or_else(|| active_space.id().map(str::to_string))
            .unwrap_or_else(|| BOOTSTRAP_SPACE_ID.to_string());
        let tab_dir = tabs.startup_dir(request.stack);
        let Ok(cwd) = spaces.workspace_dir(&space_id, tab_dir.as_deref()) else {
            continue;
        };
        let terminal = commands
            .spawn((
                TerminalBundle::with_cwd(&settings, cwd.as_deref()),
                ChildOf(request.stack),
            ))
            .id();
        commands.entity(terminal).insert(KeyboardOwner);
    }
}

type PendingPageOpen = (Without<PageOpenHandled>, Without<PageOpenError>);

#[derive(bevy::ecs::system::SystemParam)]
struct PageOpenDirectory<'w, 's> {
    saved_launches: Query<'w, 's, &'static TerminalLaunch, With<Stack>>,
    saved_processes: Query<'w, 's, &'static SavedTerminalProcess, With<Stack>>,
    persistent_service: Query<'w, 's, (), With<ServicePersistent>>,
    tabs: TabHierarchy<'w, 's>,
    settings: Res<'w, TerminalSettings>,
    spaces: SpaceConfigRead<'w>,
    active_space: FocusedSpace<'w, 's>,
    space_hierarchy: SpaceHierarchy<'w, 's>,
}

impl PageOpenDirectory<'_, '_> {
    fn saved_process(&self, stack: Entity, restoring: bool) -> Option<ProcessId> {
        if !restoring || self.persistent_service.is_empty() {
            return None;
        }
        self.saved_processes
            .get(stack)
            .ok()
            .and_then(|saved| saved.process_id.parse().ok())
    }
    fn select(
        &self,
        task: &PageOpenTask,
        restoring: bool,
        parsed: &url::Url,
    ) -> Result<(Option<TerminalLaunch>, Option<PathBuf>), String> {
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
            vmux_space::WorkspaceCwd::try_from(cwd)?.into_path()
        } else {
            let tab_dir = self.tabs.startup_dir(task.stack);
            self.spaces.workspace_dir(&space_id, tab_dir.as_deref())?
        };
        Ok((saved_launch, cwd))
    }
}

fn handle_page_open(
    tasks: Query<(Entity, &PageOpenTask, Has<PageRestore>), PendingPageOpen>,
    navigations: Query<&vmux_ecs::PageNavigation>,
    pid_indexes: Query<&pid::PidToEntity>,
    restored_stacks: Query<(), (With<Stack>, With<PageRestore>)>,
    children: Query<&Children>,
    directories: PageOpenDirectory,
    time: Res<Time>,
    mut commands: Commands,
    mut renderers: vmux_layout::warm_page::RendererPool,
) {
    for (entity, task, restoring_task) in &tasks {
        if !navigations
            .get(task.stack)
            .is_ok_and(|navigation| vmux_ecs::PageNavigationOps(*navigation).matches(task.id))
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
            let mut existing = None;
            for index in &pid_indexes {
                if let Some(terminal) = pid::PidLookup(index).get(pid) {
                    existing = Some(terminal);
                    break;
                }
            }
            if let Some(terminal) = existing {
                commands.trigger(vmux_ecs::ActivateRequest { entity: terminal });
                commands.entity(entity).insert(PageOpenHandled);
                continue;
            }
            warn!("no terminal pane for pid {pid}; spawning new");
        }
        let (saved_launch, cwd) = match directories.select(task, restoring, &parsed) {
            Ok(selected) => selected,
            Err(message) => {
                commands.entity(entity).insert(PageOpenError { message });
                continue;
            }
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
        let previous = children
            .get(task.stack)
            .map(|children| children.iter().collect::<Vec<_>>())
            .unwrap_or_default();
        for surface in &previous {
            commands
                .entity(*surface)
                .try_insert(vmux_layout::hosted_page::SurfaceBlocked);
        }
        let reattach_pid = directories.saved_process(task.stack, restoring);
        let handoff =
            vmux_layout::hosted_page::SurfaceHandoff::new(previous, task.id, 0, time.elapsed());
        let terminal = if let Some(saved_pid) = reattach_pid {
            let bundle = (
                ReattachedTerminalBundle::new(saved_pid),
                handoff,
                ChildOf(task.stack),
            );
            let entity = match renderers.take(TerminalPlugin::url(), entity) {
                Some(terminal) => {
                    commands.entity(terminal).insert(bundle);
                    terminal
                }
                None => commands.spawn(bundle).id(),
            };
            let launch = saved_launch.unwrap_or_else(|| TerminalLaunch {
                command: TerminalBundle::default_shell(&directories.settings),
                args: Vec::new(),
                cwd: cwd
                    .as_deref()
                    .filter(|dir| !dir.to_string_lossy().contains("://"))
                    .map(|dir| dir.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                env: Vec::new(),
            });
            commands.entity(entity).insert(launch);
            entity
        } else {
            let bundle = (
                TerminalBundle::with_cwd(&directories.settings, cwd.as_deref()),
                handoff,
                ChildOf(task.stack),
            );
            let entity = match renderers.take(TerminalPlugin::url(), entity) {
                Some(terminal) => {
                    commands.entity(terminal).insert(bundle);
                    terminal
                }
                None => commands.spawn(bundle).id(),
            };
            if let Some(launch) = saved_launch {
                commands.entity(entity).insert(launch);
            }
            entity
        };
        commands.entity(terminal).insert((
            KeyboardOwner,
            Visibility::Hidden,
            PageMetadata {
                url: TerminalPlugin::url().to_string(),
                title,
                bg_color: None,
                ..default()
            },
        ));
        commands.entity(entity).insert(PageOpenHandled);
    }
}
