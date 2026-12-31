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
use vmux_contract::layout::surface::{RendererPool, SurfaceBlocked, SurfaceHandoff};
use vmux_contract::layout::tab::TabHierarchy;
use vmux_contract::space::{BOOTSTRAP_SPACE_ID, SpaceWorkspaces, WorkspaceCwd};
use vmux_contract::store::PageRestore;
use vmux_contract::{
    GlobalStartupDir, PageNavigation, PageOpenError, PageOpenHandled, PageOpenTask,
};
use vmux_ecs::{ActivateRequest, KeyboardOwner, PageMetadata, PageOpenSet};
use vmux_flex::Visibility;
use vmux_transport::ServicePersistent;

use crate::settings::TerminalSettings;

use super::TerminalPlugin;
use super::bundles::{
    DefaultTerminalShell, ReattachedTerminalBundle, SavedTerminalProcess, TerminalBundle,
};
use crate::launch::TerminalLaunch;
use crate::pid;

#[cfg(test)]
mod tests;

pub(super) struct TerminalOpeningPlugin;

impl Plugin for TerminalOpeningPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (resolve_page_open, ApplyDeferred, spawn_page_open)
                .chain()
                .in_set(PageOpenSet::HandleKnownPages),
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
        let Ok(cwd) = WorkspaceCwd::try_from((
            space_workspaces.iter().next(),
            global_startup_dir.iter().next(),
            space_id.as_str(),
            tab_dir.as_deref(),
        ))
        .map(Option::<PathBuf>::from) else {
            continue;
        };
        let terminal = commands
            .spawn((
                TerminalBundle::from((settings, cwd.as_deref())),
                ChildOf(request.stack),
            ))
            .id();
        commands.entity(terminal).insert(KeyboardOwner);
    }
}

#[derive(Component)]
struct ResolvedTerminalOpen {
    saved_launch: Option<TerminalLaunch>,
    cwd: Option<PathBuf>,
    title: String,
    restoring: bool,
}

fn resolve_page_open(
    tasks: Query<
        (Entity, &PageOpenTask, Has<PageRestore>),
        (
            Without<PageOpenHandled>,
            Without<PageOpenError>,
            Without<ResolvedTerminalOpen>,
        ),
    >,
    stacks: Query<(
        Option<&PageNavigation>,
        Has<Stack>,
        Has<PageRestore>,
        Option<&TerminalLaunch>,
    )>,
    env: Query<
        (
            Option<&pid::PidToEntity>,
            Option<&SpaceWorkspaces>,
            Option<&GlobalStartupDir>,
        ),
        Or<(
            With<pid::PidToEntity>,
            With<SpaceWorkspaces>,
            With<GlobalStartupDir>,
        )>,
    >,
    tabs: TabHierarchy,
    active_space: FocusedSpace,
    space_hierarchy: SpaceHierarchy,
    mut commands: Commands,
) {
    let space_workspaces = env.iter().find_map(|(_, ws, _)| ws);
    let global_startup_dir = env.iter().find_map(|(_, _, dir)| dir);
    for (entity, task, restoring_task) in &tasks {
        let Ok((navigation, is_stack, stack_restoring, stack_launch)) = stacks.get(task.stack)
        else {
            continue;
        };
        if !navigation.is_some_and(|navigation| navigation.0 == task.id) {
            continue;
        }
        let restoring = restoring_task || (is_stack && stack_restoring);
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
            let Ok(target_pid) = path.parse::<u32>() else {
                commands.entity(entity).insert(PageOpenError {
                    message: format!("malformed terminal URL '{}'", task.url),
                });
                continue;
            };
            let existing = env
                .iter()
                .filter_map(|(index, _, _)| index)
                .find_map(|index| index.by_pid.get(&target_pid).copied());
            if let Some(terminal) = existing {
                commands.trigger(ActivateRequest { entity: terminal });
                commands.entity(entity).insert(PageOpenHandled);
                continue;
            }
            warn!("no terminal pane for pid {target_pid}; spawning new");
        }
        let space_id = space_hierarchy
            .id(task.stack)
            .or_else(|| active_space.id().map(str::to_string))
            .unwrap_or_else(|| BOOTSTRAP_SPACE_ID.to_string());
        let saved_launch = (restoring && is_stack)
            .then_some(stack_launch)
            .flatten()
            .cloned();
        let cwd_param = parsed
            .query_pairs()
            .find(|(key, _)| key == "cwd")
            .map(|(_, value)| value.into_owned());
        let cwd_result = if let Some(launch) = saved_launch.as_ref() {
            Ok(Some(PathBuf::from(&launch.cwd)))
        } else if let Some(cwd) = cwd_param.as_deref() {
            WorkspaceCwd::try_from(cwd)
                .map(Option::from)
                .map_err(|e| e.to_string())
        } else {
            let tab_dir = tabs.startup_dir(task.stack);
            WorkspaceCwd::try_from((
                space_workspaces,
                global_startup_dir,
                space_id.as_str(),
                tab_dir.as_deref(),
            ))
            .map(Option::<PathBuf>::from)
            .map_err(|e| e.to_string())
        };
        let cwd = match cwd_result {
            Ok(cwd) => cwd,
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
        commands.entity(entity).insert(ResolvedTerminalOpen {
            saved_launch,
            cwd,
            title,
            restoring,
        });
    }
}

fn spawn_page_open(
    tasks: Query<
        (Entity, &PageOpenTask, &ResolvedTerminalOpen),
        (Without<PageOpenHandled>, Without<PageOpenError>),
    >,
    stacks: Query<(Option<&Children>, Has<Stack>, Option<&SavedTerminalProcess>)>,
    persistent_service: Query<(), With<ServicePersistent>>,
    settings_q: Query<&TerminalSettings>,
    time: Res<Time>,
    mut commands: Commands,
    mut renderers: RendererPool,
) {
    let default_settings = TerminalSettings::default();
    let settings = settings_q.iter().next().unwrap_or(&default_settings);
    let persistent = !persistent_service.is_empty();
    for (entity, task, resolved) in &tasks {
        let (previous, saved_pid) = match stacks.get(task.stack) {
            Ok((children, is_stack, saved_process)) => {
                let previous = children
                    .map(|children| children.iter().collect::<Vec<_>>())
                    .unwrap_or_default();
                let saved_pid = if resolved.restoring && persistent && is_stack {
                    saved_process.and_then(|saved| saved.process_id.parse::<ProcessId>().ok())
                } else {
                    None
                };
                (previous, saved_pid)
            }
            Err(_) => (Vec::new(), None),
        };
        for surface in &previous {
            commands.entity(*surface).try_insert(SurfaceBlocked);
        }
        let handoff = SurfaceHandoff::from((previous, task.id, 0, time.elapsed()));
        let terminal = renderers
            .take(TerminalPlugin::url(), entity)
            .unwrap_or_else(|| commands.spawn_empty().id());
        if let Some(saved_pid) = saved_pid {
            let launch = resolved
                .saved_launch
                .clone()
                .unwrap_or_else(|| TerminalLaunch {
                    command: DefaultTerminalShell::from(settings).0,
                    args: Vec::new(),
                    cwd: resolved
                        .cwd
                        .as_deref()
                        .filter(|dir| !dir.to_string_lossy().contains("://"))
                        .map(|dir| dir.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    env: Vec::new(),
                });
            commands.entity(terminal).insert((
                ReattachedTerminalBundle::from(saved_pid),
                handoff,
                ChildOf(task.stack),
                launch,
            ));
        } else {
            commands.entity(terminal).insert((
                TerminalBundle::from((settings, resolved.cwd.as_deref())),
                handoff,
                ChildOf(task.stack),
            ));
            if let Some(launch) = resolved.saved_launch.clone() {
                commands.entity(terminal).insert(launch);
            }
        }
        commands.entity(terminal).insert((
            KeyboardOwner,
            Visibility::Hidden,
            PageMetadata {
                url: TerminalPlugin::url().to_string(),
                title: resolved.title.clone(),
                bg_color: None,
                ..Default::default()
            },
        ));
        commands
            .entity(entity)
            .remove::<ResolvedTerminalOpen>()
            .insert(PageOpenHandled);
    }
}
