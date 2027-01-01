use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_asset::AssetPlugin;
use bevy_ecs::prelude::*;
use bevy_input::InputPlugin as BevyInputPlugin;
use bevy_window::prelude::*;
use bevy_window::{ExitCondition, PrimaryWindow, WindowPlugin, WindowResolution};
use vmux_api::protocol::ClientMessage;
use vmux_api::{BinEvent, UiEventPermissions};
use vmux_command::ReadCommandRequests;
use vmux_contract::address::AddressPlugin;
use vmux_contract::agent::AgentRequestDispatchPlugin;
use vmux_contract::event::TerminalUiState;
use vmux_contract::store::WorkspaceRestore;
use vmux_contract::terminal::TerminalLaunch;
use vmux_contract::{PageNavigation, PageOpenError, PageOpenHandled, PageOpenTask};
use vmux_ecs::LastActivatedAt;
use vmux_ecs::page::{PagePlugin, PageReady};
use vmux_ecs::time;
use vmux_ecs::ui::{UiEmitEvent, UiIpcEpoch, UiIpcGeneration, UiIpcNavigationRevision, UiIpcReady};
use vmux_ecs::{
    Active, FrameSet, PageOpenId, PageOpenRequest, PageOpenSet, PageOpenTarget, ShutdownSet,
    UiState,
};
use vmux_profile::{Isolated, Paths, ProfileBootstrapSpec, ProjectsRoot};
use vmux_project::ProjectPlugin;
use vmux_project::filesystem::FilesystemPlugin;
use vmux_setting::state::SettingsUiState;
use vmux_setting::{Settings, SettingsLoadSet, SystemAppearance};
use vmux_shell::settings::LayoutSettings;
use vmux_shell::space::{EffectiveStartupDir, Space, SpaceId};
use vmux_shell::stack::{ActiveTabParam, CloseStackSet, LayoutFocus, StackBundle};
use vmux_shell::state::LayoutUiState;
use vmux_shell::{LayoutRestoreRequest, LayoutStartupSet};
use vmux_shortcut::ShortcutPlugin;
use vmux_space::model::BOOTSTRAP_SPACE_ID;
use vmux_space::{
    GlobalStartupUrl, SpaceConfig, SpaceKey, SpaceProject, SpaceProjectRecord, Spaces,
};
use vmux_store::{AutoSaveSet, DocumentStoreSet};
use vmux_terminal::{Terminal, TerminalPlugin, TerminalSettings, TerminalTheme};

use crate::platform::{LoginShell, ProcessTuiEnv, SystemAppearanceScheme, TuiEnvConfig};
use crate::service::ServiceBridgePlugin;

pub(crate) use projection::{LayoutProjection, TerminalProcessLookup};
use tracker::{CloseWatchSet, CommandTrackSet, CommandTrackerPlugin, ModalTrackSet};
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
mod tracker;
mod tree;
mod types;

pub(crate) struct TuiRuntimePlugin {
    pub cols: u16,
    pub rows: u16,
    pub store_root: PathBuf,
    pub config: DesktopConfig,
    pub prefer_daemon: bool,
}

impl From<&TuiRuntimePlugin> for BootConfig {
    fn from(plugin: &TuiRuntimePlugin) -> Self {
        Self {
            layout: plugin.config.layout.clone(),
            terminal: plugin.config.terminal.clone(),
            spaces: plugin.config.spaces.clone(),
            startup_url: plugin.config.startup_url.clone(),
            shell_override: plugin.config.shell_override.clone(),
            cwd: plugin.config.cwd.clone(),
            isolated_config: plugin.config.isolated_config,
            cols: plugin.cols,
            rows: plugin.rows,
            store_root: plugin.store_root.clone(),
            profile: plugin.config.profile.clone(),
        }
    }
}

impl Plugin for TuiRuntimePlugin {
    fn build(&self, app: &mut App) {
        let boot = BootConfig::from(self);
        let world = app.world_mut();
        if let Ok(mut existing) = world.query::<&mut BootConfig>().single_mut(world) {
            *existing = boot;
        } else {
            world.spawn((Name::new("BootConfig"), boot));
        }
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            (AssetPlugin::default(), BevyInputPlugin),
            WindowPlugin {
                primary_window: None,
                close_when_requested: false,
                exit_condition: ExitCondition::DontExit,
                ..Default::default()
            },
            (
                vmux_ecs::ErrorHandlerPlugin::default(),
                vmux_ecs::ScheduleExecutorPlugin::default(),
            ),
            (time::TimePlugin, vmux_ecs::PrimitivesPlugin),
            (vmux_ecs::OperationPlugin, vmux_ecs::ShutdownPlugin),
            (vmux_manifest::RegistryPlugin, vmux_job::JobsPlugin),
            (vmux_flex::FlexPlugin, vmux_flex::WindowViewportPlugin),
            (vmux_profile::ProfilePlugin, vmux_ecs::UiIpcPlugin),
            (AgentRequestDispatchPlugin, PagePlugin, AddressPlugin),
        ))
        .add_plugins((
            (
                vmux_setting::SettingPlugin,
                vmux_command::CommandPlugin::default(),
            ),
            (
                vmux_shell::LayoutPlugin,
                vmux_shell::LayoutRuntimePlugin,
                vmux_space::SpacePlugin,
            ),
            (ShortcutPlugin::default(), ProjectPlugin),
            ServiceBridgePlugin {
                prefer_daemon: self.prefer_daemon,
            },
            (FilesystemPlugin, TerminalPlugin, CommandTrackerPlugin),
        ))
        .add_message::<PageOpenRequest>()
        .add_message::<TuiDetachRequest>()
        .configure_sets(
            Update,
            (
                CloseWatchSet.before(CloseStackSet),
                CommandTrackSet.in_set(ReadCommandRequests),
                ModalTrackSet.after(ReadCommandRequests),
                (
                    PageOpenSet::ResolveTarget,
                    PageOpenSet::HandleKnownPages,
                    PageOpenSet::Fallback,
                    PageOpenSet::Respond,
                )
                    .chain()
                    .after(ReadCommandRequests),
                (
                    DocumentStoreSet::Collect,
                    DocumentStoreSet::Sync,
                    DocumentStoreSet::Dispatch,
                )
                    .chain(),
                DocumentStoreSet::Collect.in_set(FrameSet::Io),
                DocumentStoreSet::Sync.in_set(FrameSet::Reconcile),
                DocumentStoreSet::Dispatch.in_set(FrameSet::Reconcile),
            ),
        )
        .configure_sets(Last, ShutdownSet::Request.before(AutoSaveSet::Flush))
        .add_systems(PreStartup, spawn_bootstrap)
        .add_systems(
            Startup,
            (
                ensure_headless_permissions,
                (apply_config, seed_bootstrap_workspace, detect_appearance)
                    .chain()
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
                resolve_page_opens.in_set(PageOpenSet::ResolveTarget),
                finish_page_opens.in_set(PageOpenSet::Respond),
                detach_terminals,
            ),
        );
    }
}

fn spawn_bootstrap(boots: Query<&BootConfig>, mut commands: Commands) {
    let Ok(boot) = boots.single() else {
        return;
    };
    let (paths, projects_root) = if boot.isolated_config {
        let paths = Paths::from((Isolated, boot.profile.clone(), boot.store_root.clone()));
        (paths, boot.store_root.join("projects"))
    } else {
        assert!(
            boot.store_root.is_absolute(),
            "store directory must be absolute"
        );
        let mut paths = Paths::from(boot.profile.clone());
        paths.store_override = Some(boot.store_root.clone());
        let projects = paths.config.join("projects");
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
            ..Default::default()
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
        if current.is_none_or(|root| root.0 != directory.0.0) {
            commands
                .entity(entity)
                .insert(vmux_project::Root(directory.0.0.clone()));
        }
    }
}

fn keep_confirm_disabled(mut terminal: Query<&mut TerminalSettings>) {
    if let Ok(mut terminal) = terminal.single_mut()
        && terminal.confirm_close
    {
        terminal.confirm_close = false;
    }
}

fn apply_login_shell(
    trigger: On<Add<TerminalLaunch>>,
    configs: Query<&BootConfig>,
    mut launches: Query<&mut TerminalLaunch>,
) {
    let Ok(config) = configs.single() else {
        return;
    };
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
                    .spawn((
                        StackBundle::default(),
                        LastActivatedAt(vmux_ecs::UnixMillis::now().0),
                        ChildOf(pane),
                    ))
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
                        .spawn((
                            StackBundle::default(),
                            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
                            ChildOf(pane),
                        ))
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
        commands.entity(stack).insert(PageNavigation(id));
        commands.spawn(PageOpenTask {
            id,
            stack,
            url,
            request_id: request.request_id,
        });
    }
}

fn finish_page_opens(
    done: Query<
        Entity,
        (
            With<PageOpenTask>,
            Or<(With<PageOpenHandled>, With<PageOpenError>)>,
        ),
    >,
    mut commands: Commands,
) {
    for entity in &done {
        commands.entity(entity).despawn();
    }
}

fn apply_config(
    mut configs: Query<&mut BootConfig>,
    mut space_config: Query<&mut SpaceConfig>,
    mut terminal_settings: Query<&mut TerminalSettings>,
    mut layout_settings: Query<&mut LayoutSettings>,
    mut startup_urls: Query<&mut GlobalStartupUrl>,
) {
    let Ok(mut config) = configs.single_mut() else {
        return;
    };
    let Ok(mut space_config) = space_config.single_mut() else {
        return;
    };
    let Ok(mut terminal_settings) = terminal_settings.single_mut() else {
        return;
    };
    let Ok(mut layout_settings) = layout_settings.single_mut() else {
        return;
    };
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
        if let Some(url) = &config.startup_url
            && let Some(mut startup_url) = startup_urls.iter_mut().next()
        {
            startup_url.0.clone_from(url);
        }
    }
    if config.shell_override.is_none() {
        config.shell_override =
            if let Some(override_shell) = TuiEnvConfig::from(ProcessTuiEnv).shell_override {
                Some(override_shell)
            } else {
                let default_env_shell = TerminalTheme::default().shell;
                let has_explicit_shell = terminal_settings
                    .shell
                    .as_deref()
                    .is_some_and(|value| !value.trim().is_empty())
                    || terminal_settings.themes.iter().any(|entry| {
                        entry.name == terminal_settings.default_theme
                            && !entry.shell.trim().is_empty()
                            && entry.shell != default_env_shell
                    });
                if has_explicit_shell {
                    None
                } else {
                    LoginShell::from(()).0
                }
            };
    }
    terminal_settings.confirm_close = false;
}

fn seed_bootstrap_workspace(
    configs: Query<&BootConfig>,
    mut space_config: Query<&mut SpaceConfig>,
    restores: Query<&WorkspaceRestore>,
    mut bootstrap_spaces: Query<(&SpaceId, &mut EffectiveStartupDir), With<Space>>,
    mut commands: Commands,
) {
    let Ok(config) = configs.single() else {
        return;
    };
    let Ok(mut space_config) = space_config.single_mut() else {
        return;
    };
    let store_restored = restores.iter().any(|restore| restore.store_present);
    let has_named_spaces = space_config.spaces.values().any(|overrides| {
        overrides
            .name
            .as_deref()
            .is_some_and(|name| !name.trim().is_empty())
    });
    let has_project = SpaceKey::try_from((
        &SpaceKey(BOOTSTRAP_SPACE_ID.to_string()),
        &space_config.spaces,
    ))
    .ok()
    .and_then(|key| space_config.spaces.get(&key.0))
    .is_some_and(|space| Option::<&str>::from(space).is_some());
    if !store_restored && !has_named_spaces && !has_project && !config.cwd.as_os_str().is_empty() {
        let _ = Box::<dyn FnOnce(&mut SpaceConfig) -> bool>::from(SpaceProjectRecord {
            space_id: BOOTSTRAP_SPACE_ID.to_string(),
            project: SpaceProject::from(config.cwd.to_string_lossy().into_owned()),
        })(&mut space_config);
        for (space_id, mut startup_dir) in &mut bootstrap_spaces {
            if space_id.0.eq_ignore_ascii_case(BOOTSTRAP_SPACE_ID) && startup_dir.0.is_none() {
                startup_dir.0 = Some(config.cwd.clone());
            }
        }
    }
    if !store_restored {
        commands.write_message(LayoutRestoreRequest);
    }
}

fn detect_appearance(mut appearance: Query<&mut SystemAppearance>) {
    let detected = SystemAppearanceScheme::from(()).0;
    for mut system in &mut appearance {
        system.0 = Some(detected);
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

fn mark_ready(
    surfaces: Query<
        Entity,
        (
            Without<SurfaceReadySent>,
            Or<(
                With<UiState<LayoutUiState>>,
                With<Terminal>,
                With<Spaces>,
                With<Settings>,
            )>,
        ),
    >,
    mut commands: Commands,
) {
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

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TuiDetachRequest;

fn detach_terminals(
    mut requests: MessageReader<TuiDetachRequest>,
    persistent: Query<(), With<vmux_transport::ServicePersistent>>,
    terminals: Query<&vmux_api::ProcessId, (With<Terminal>, Without<vmux_terminal::ProcessExited>)>,
    mut service_requests: MessageWriter<vmux_transport::ServiceRequest>,
    mut commands: Commands,
) {
    if requests.read().count() == 0 || persistent.is_empty() {
        return;
    }
    commands.insert_resource(vmux_transport::ServiceDetaching);
    for process_id in &terminals {
        service_requests.write(vmux_transport::ServiceRequest(
            ClientMessage::DetachProcess {
                process_id: *process_id,
            },
        ));
    }
}
