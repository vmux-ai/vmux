use std::path::PathBuf;

use bevy::asset::AssetPlugin;
use bevy::input::InputPlugin as BevyInputPlugin;
use bevy::prelude::*;
use bevy::window::{ExitCondition, PrimaryWindow, WindowPlugin, WindowResolution};
use vmux_api::{BinEvent, UiEventPermissions};
use vmux_command::{CommandBarOpenRequest, CommandInvocation, ReadCommandRequests};
use vmux_ecs::LastActivatedAt;
use vmux_ecs::event::TerminalUiState;
use vmux_ecs::page::PageReady;
use vmux_ecs::profile::{ProfileBootstrapSpec, ProfilePaths, ProjectsRoot};
use vmux_ecs::store::WorkspaceRestore;
use vmux_ecs::terminal::TerminalLaunch;
use vmux_ecs::ui::{UiEmitEvent, UiIpcEpoch, UiIpcGeneration, UiIpcNavigationRevision, UiIpcReady};
use vmux_ecs::{
    Active, PageNavigation, PageOpenError, PageOpenHandled, PageOpenId, PageOpenRequest,
    PageOpenSet, PageOpenTarget, PageOpenTask, UiState,
};
use vmux_layout::pane::{CloseRequest as PaneCloseRequest, Pane};
use vmux_layout::presentation::Retiring;
use vmux_layout::settings::LayoutSettings;
use vmux_layout::space::{EffectiveStartupDir, FocusedSpace, Space, SpaceId};
use vmux_layout::stack::{
    ActiveTabParam, CloseRequest as StackCloseRequest, CloseStackReason, CloseStackRequest,
    CloseStackSet, LayoutFocus, Stack,
};
use vmux_layout::state::LayoutUiState;
use vmux_layout::tab::{
    ChooseTreeRequest, CloseRequest as TabCloseRequest, FindWindowRequest, RenameTabPromptRequest,
    Tab,
};
use vmux_layout::{LayoutRestoreRequest, LayoutStartupSet};
use vmux_setting::state::SettingsUiState;
use vmux_setting::{ResolvedScheme, Settings, SettingsLoadSet, SystemAppearance};
use vmux_space::model::BOOTSTRAP_SPACE_ID;
use vmux_space::{
    GlobalStartupUrl, SpaceConfig, SpaceKey, SpaceProject, SpaceProjectRecord, Spaces,
};
use vmux_terminal::{Terminal, TerminalPlugin, TerminalSettings};

use crate::platform::{Host, WorkspacePlatform};
use crate::service::ServiceBridgePlugin;

pub(crate) use projection::{LayoutProjection, TerminalProcessLookup};
pub(crate) use tree::{PowerOverlayState, WorkspaceTreeQuery, WorkspaceWindowQuery};
use types::SurfaceReadySent;
pub(crate) use types::{
    BootConfig, CommandTracker, FindWindowEntry, PaneRect, TerminalPtySize, TerminalScrollTop,
    TreeEntry, TreeEntryKind,
};
pub use types::{DesktopConfig, Divider, PaneView, Rect, SplitAxis};

mod projection;
#[cfg(test)]
mod tests;
mod tree;
mod types;

pub(crate) struct TuiRuntimePlugin {
    pub cols: u16,
    pub rows: u16,
    pub store_root: PathBuf,
    pub config: DesktopConfig,
    pub prefer_daemon: bool,
}

impl Plugin for TuiRuntimePlugin {
    fn build(&self, app: &mut App) {
        let boot = BootConfig {
            layout: self.config.layout.clone(),
            terminal: self.config.terminal.clone(),
            spaces: self.config.spaces.clone(),
            startup_url: self.config.startup_url.clone(),
            shell_override: self.config.shell_override.clone(),
            cwd: self.config.cwd.clone(),
            isolated_config: self.config.isolated_config,
            cols: self.cols,
            rows: self.rows,
            store_root: self.store_root.clone(),
            profile: self.config.profile.clone(),
        };
        app.insert_resource(boot)
            .init_resource::<CommandTracker>()
            .add_plugins((
                MinimalPlugins,
                AssetPlugin::default(),
                BevyInputPlugin,
                WindowPlugin {
                    primary_window: None,
                    close_when_requested: false,
                    exit_condition: ExitCondition::DontExit,
                    ..default()
                },
                vmux_ecs::ScheduleExecutorPlugin::default(),
                vmux_ecs::PrimitivesPlugin,
                vmux_ecs::OperationPlugin,
                vmux_ecs::ShutdownPlugin,
                vmux_job::JobsPlugin,
                vmux_flex::FlexPlugin,
                vmux_flex::WindowViewportPlugin,
                vmux_ecs::profile::ProfilePlugin,
                vmux_ecs::page::PagePlugin,
            ))
            .add_plugins((
                vmux_setting::SettingsPlugin,
                vmux_command::CommandPlugin,
                vmux_layout::LayoutPlugin,
                vmux_layout::LayoutRuntimePlugin,
                vmux_space::SpacePlugin,
                vmux_shortcut::ShortcutPlugin,
                ServiceBridgePlugin {
                    prefer_daemon: self.prefer_daemon,
                },
                vmux_project::ProjectPlugin,
                vmux_project::filesystem::FilesystemPlugin,
                TerminalPlugin,
            ))
            .add_message::<PageOpenRequest>()
            .add_message::<TuiQuitRequest>()
            .add_message::<TuiOpenSettingsRequest>()
            .add_message::<TuiDetachRequest>()
            .configure_sets(
                Update,
                (
                    PageOpenSet::ResolveTarget,
                    PageOpenSet::HandleKnownPages,
                    PageOpenSet::Fallback,
                    PageOpenSet::Respond,
                )
                    .chain()
                    .after(ReadCommandRequests),
            )
            .add_systems(PreStartup, spawn_bootstrap)
            .add_systems(
                Startup,
                (
                    ensure_headless_permissions,
                    apply_config
                        .after(SettingsLoadSet)
                        .after(LayoutStartupSet::Window)
                        .after(LayoutStartupSet::Store)
                        .before(LayoutStartupSet::DefaultTab),
                ),
            )
            .add_observer(apply_login_shell)
            .add_observer(accept_surface_emit)
            .add_systems(PreUpdate, mark_ready)
            .add_systems(
                Update,
                (
                    mark_ready,
                    bind_projects_root.before(vmux_project::StoreSet::Load),
                    keep_confirm_disabled,
                    watch_last_pane_exit.before(CloseStackSet),
                    track_commands.in_set(ReadCommandRequests),
                    track_tui_modals.after(ReadCommandRequests),
                    track_command_bar.after(track_tui_modals),
                    resolve_page_opens.in_set(PageOpenSet::ResolveTarget),
                    finish_page_opens.in_set(PageOpenSet::Respond),
                    detach_terminals,
                ),
            );
    }
}

fn spawn_bootstrap(boot: Res<BootConfig>, mut commands: Commands) {
    let (paths, projects_root) = if boot.isolated_config {
        let paths = ProfilePaths::isolated_at(boot.profile.clone(), boot.store_root.clone());
        (paths, boot.store_root.join("projects"))
    } else {
        let paths =
            ProfilePaths::for_profile(boot.profile.clone()).with_store(boot.store_root.clone());
        let projects = paths.projects();
        (paths, projects)
    };
    commands.spawn(ProfileBootstrapSpec {
        profile: boot.profile.clone(),
        paths,
        test: boot.isolated_config,
        projects_root,
    });
    commands.spawn((
        Window {
            resolution: WindowResolution::new(u32::from(boot.cols) * 8, u32::from(boot.rows) * 16),
            ..default()
        },
        PrimaryWindow,
        Active,
    ));
}

fn bind_projects_root(
    profiles: Query<(Entity, &ProjectsRoot, Option<&vmux_project::Root>)>,
    mut commands: Commands,
) {
    for (entity, directory, current) in &profiles {
        if current.is_none_or(|root| root.0 != directory.0.path()) {
            commands
                .entity(entity)
                .insert(vmux_project::Root(directory.0.path().to_path_buf()));
        }
    }
}

fn keep_confirm_disabled(mut terminal: ResMut<TerminalSettings>) {
    if terminal.confirm_close {
        terminal.confirm_close = false;
    }
}

type ActiveTabFilter = (With<Tab>, Without<Retiring>);
type ActiveStackFilter = (With<Stack>, Without<Retiring>);

#[allow(clippy::too_many_arguments)]
fn watch_last_pane_exit(
    focused_space: FocusedSpace,
    tabs: Query<(Entity, &ChildOf), ActiveTabFilter>,
    focus: LayoutFocus,
    pane_children: Query<&Children, With<Pane>>,
    stacks: Query<(), ActiveStackFilter>,
    mut stack_closes: MessageReader<StackCloseRequest>,
    mut direct_stack_closes: MessageReader<CloseStackRequest>,
    mut pane_closes: MessageReader<PaneCloseRequest>,
    mut tab_closes: MessageReader<TabCloseRequest>,
    mut tracker: ResMut<CommandTracker>,
) {
    let has_stack_close = stack_closes.read().count() > 0;
    let has_direct_stack_close = direct_stack_closes
        .read()
        .any(|request| request.reason == CloseStackReason::ByUser);
    let has_pane_close = pane_closes.read().count() > 0;
    let has_tab_close = tab_closes.read().count() > 0;
    let close_requested =
        has_stack_close || has_direct_stack_close || has_pane_close || has_tab_close;
    let space = focused_space.entity();
    let mut active_pages = 0usize;
    for (tab, parent) in &tabs {
        if space.is_some_and(|space| parent.parent() != space) {
            continue;
        }
        for leaf in focus.leaves(tab) {
            if let Ok(children) = pane_children.get(leaf) {
                active_pages += children
                    .iter()
                    .filter(|&child| stacks.contains(child))
                    .count();
            }
        }
    }
    if close_requested && active_pages == 1 && tracker.prev_pages == 1 {
        tracker.exit_requested = true;
    }
    tracker.prev_pages = active_pages;
}

fn apply_login_shell(
    trigger: On<Add<TerminalLaunch>>,
    config: Res<BootConfig>,
    mut launches: Query<&mut TerminalLaunch>,
) {
    let Some(shell) = config.shell_override.as_deref() else {
        return;
    };
    if let Ok(mut launch) = launches.get_mut(trigger.entity)
        && launch.args.is_empty()
    {
        launch.command = shell.to_owned();
    }
}

fn resolve_page_opens(
    mut requests: MessageReader<PageOpenRequest>,
    active_tab: ActiveTabParam,
    focus: LayoutFocus,
    mut commands: Commands,
) {
    for request in requests.read() {
        let stack = match request.target {
            PageOpenTarget::Stack(stack) => Some(stack),
            PageOpenTarget::NewStackInPane(pane) => Some(
                commands
                    .spawn((Stack::bundle(), LastActivatedAt::now(), ChildOf(pane)))
                    .id(),
            ),
            PageOpenTarget::ActiveStackInPane(pane) => focus.stack(pane),
            PageOpenTarget::ActiveStack => active_tab
                .get()
                .and_then(|tab| focus.pane(tab))
                .and_then(|pane| focus.stack(pane)),
            PageOpenTarget::NewStack | PageOpenTarget::SplitColumn { .. } => active_tab
                .get()
                .and_then(|tab| focus.pane(tab))
                .map(|pane| {
                    commands
                        .spawn((Stack::bundle(), LastActivatedAt::now(), ChildOf(pane)))
                        .id()
                }),
            PageOpenTarget::ContainingStack(_) => None,
        };
        let Some(stack) = stack else {
            continue;
        };
        let id = PageOpenId::new();
        let url = if request.url.starts_with(TerminalPlugin::url()) {
            request.url.clone()
        } else {
            TerminalPlugin::url().to_string()
        };
        commands.entity(stack).insert(PageNavigation::new(id));
        commands.spawn(PageOpenTask {
            id,
            stack,
            url,
            request_id: request.request_id,
        });
    }
}

type FinishedPageOpens = (
    With<PageOpenTask>,
    Or<(With<PageOpenHandled>, With<PageOpenError>)>,
);

type PendingHeadlessSurfaces = (
    Without<SurfaceReadySent>,
    Or<(
        With<UiState<LayoutUiState>>,
        With<Terminal>,
        With<Spaces>,
        With<Settings>,
    )>,
);

fn finish_page_opens(done: Query<Entity, FinishedPageOpens>, mut commands: Commands) {
    for entity in &done {
        commands.entity(entity).despawn();
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_config(
    mut config: ResMut<BootConfig>,
    mut space_config: ResMut<SpaceConfig>,
    mut terminal_settings: ResMut<TerminalSettings>,
    mut layout_settings: ResMut<LayoutSettings>,
    mut startup_url: ResMut<GlobalStartupUrl>,
    mut appearance: Query<&mut SystemAppearance>,
    restores: Query<&WorkspaceRestore>,
    mut bootstrap_spaces: Query<(&SpaceId, &mut EffectiveStartupDir), With<Space>>,
    mut commands: Commands,
) {
    if config.isolated_config {
        if let Some(layout) = &config.layout {
            *layout_settings = layout.clone();
        }
        if let Some(terminal) = &config.terminal {
            *terminal_settings = terminal.clone();
        }
        if let Some(spaces) = &config.spaces {
            *space_config = spaces.clone();
        }
        if let Some(url) = &config.startup_url {
            startup_url.0.clone_from(url);
        }
    }
    if config.shell_override.is_none() {
        config.shell_override = DesktopConfig::resolve_shell_override(&terminal_settings);
    }
    let store_restored = restores.iter().any(|restore| restore.store_present);
    let has_named_spaces = space_config.spaces.values().any(|overrides| {
        overrides
            .name
            .as_deref()
            .is_some_and(|name| !name.trim().is_empty())
    });
    let has_project = SpaceKey(BOOTSTRAP_SPACE_ID.to_string())
        .find_in(&space_config.spaces)
        .is_some_and(|space| space.active_dir().is_some());
    if !store_restored && !has_named_spaces && !has_project && !config.cwd.as_os_str().is_empty() {
        SpaceProjectRecord {
            space_id: BOOTSTRAP_SPACE_ID.to_string(),
            project: SpaceProject::at(config.cwd.to_string_lossy().into_owned()),
        }
        .remember_into(&mut space_config);
        for (space_id, mut startup_dir) in &mut bootstrap_spaces {
            if space_id.0.eq_ignore_ascii_case(BOOTSTRAP_SPACE_ID) && startup_dir.0.is_none() {
                startup_dir.0 = Some(config.cwd.clone());
            }
        }
    }
    terminal_settings.confirm_close = false;
    let detected = if cfg!(target_os = "macos")
        && vmux_path::BoundedFile::read_following_symlinks(
            Host::home_dir().join("Library/Preferences/.GlobalPreferences.plist"),
            1024 * 1024,
        )
        .is_ok_and(|bytes| !Host::plist_has_dark_style(&bytes))
    {
        ResolvedScheme::Light
    } else {
        ResolvedScheme::Dark
    };
    for mut system in &mut appearance {
        system.0 = Some(detected);
    }
    if !store_restored {
        commands.write_message(LayoutRestoreRequest);
    }
}

fn accept_surface_emit(event: On<UiEmitEvent>) {
    event.receipt.mark_delivered();
}

fn ensure_headless_permissions(existing: Query<&UiEventPermissions>, mut commands: Commands) {
    let entries: [(&'static str, bool, &'static [&'static str]); 3] = [
        ("vmux://layout/", false, &[LayoutUiState::PERMISSION]),
        ("vmux://settings/", false, &[SettingsUiState::PERMISSION]),
        ("vmux://terminal/", true, &[TerminalUiState::PERMISSION]),
    ];
    for (url, owns_subtree, permissions) in entries {
        if !existing.iter().any(|entry| entry.url == url) {
            commands.spawn(UiEventPermissions {
                url,
                owns_subtree,
                permissions,
            });
        }
    }
}

fn mark_ready(surfaces: Query<Entity, PendingHeadlessSurfaces>, mut commands: Commands) {
    for entity in &surfaces {
        commands.entity(entity).insert((
            SurfaceReadySent,
            PageReady {},
            UiIpcReady,
            UiIpcGeneration(1),
            UiIpcNavigationRevision(1),
            UiIpcEpoch(1),
        ));
        commands.trigger(vmux_ecs::UiPageReady { page: entity });
    }
}

#[vmux_command::command(decode, "quit")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
struct TuiQuitRequest;

#[vmux_command::command(decode, "open_settings")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
struct TuiOpenSettingsRequest;

fn track_commands(
    mut invocations: MessageReader<CommandInvocation>,
    mut tracker: ResMut<CommandTracker>,
) {
    for invocation in invocations.read() {
        tracker.dispatched = true;
        if TuiQuitRequest::try_from(invocation).is_ok() {
            tracker.exit_requested = true;
        } else if TuiOpenSettingsRequest::try_from(invocation).is_ok() {
            tracker.settings_requested = true;
        }
    }
}

fn track_tui_modals(
    mut choose_tree: MessageReader<ChooseTreeRequest>,
    mut find_window: MessageReader<FindWindowRequest>,
    mut rename_prompts: MessageReader<RenameTabPromptRequest>,
    mut tracker: ResMut<CommandTracker>,
) {
    if choose_tree.read().count() > 0 {
        tracker.choose_tree_requested = true;
    }
    for req in find_window.read() {
        tracker.find_window_requested = true;
        tracker.find_window_query = req.query.clone();
    }
    for prompt in rename_prompts.read() {
        tracker.rename_tab_requested = Some((prompt.tab, prompt.current_name.clone()));
    }
}

fn track_command_bar(
    mut requests: MessageReader<CommandBarOpenRequest>,
    mut tracker: ResMut<CommandTracker>,
) {
    for _ in requests.read() {
        if !tracker.choose_tree_requested
            && !tracker.find_window_requested
            && tracker.rename_tab_requested.is_none()
        {
            tracker.space_picker_requested = true;
        }
    }
}

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TuiDetachRequest;

fn detach_terminals(
    mut requests: MessageReader<TuiDetachRequest>,
    persistent: Query<(), With<vmux_ecs::service::ServicePersistent>>,
    terminals: Query<&vmux_api::ProcessId, (With<Terminal>, Without<vmux_terminal::ProcessExited>)>,
    mut service_requests: MessageWriter<vmux_ecs::service::ServiceRequest>,
    mut commands: Commands,
) {
    if requests.read().count() == 0 || persistent.is_empty() {
        return;
    }
    commands.insert_resource(vmux_ecs::service::ServiceDetaching);
    for process_id in &terminals {
        service_requests.write(vmux_ecs::service::ServiceRequest(
            vmux_api::protocol::ClientMessage::DetachProcess {
                process_id: *process_id,
            },
        ));
    }
}
