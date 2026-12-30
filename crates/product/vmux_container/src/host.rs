use std::any::TypeId;
use std::env;
use std::io::ErrorKind;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::time::Instant;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::Task;
use vmux_ecs::page::{HostedPage, PageHydrationPlugin, PageManifestPlugin};
use vmux_ecs::time::Clock;
use vmux_ecs::{
    PageHydration, PageHydrationCompleted, PageHydrationSet, PageHydrationState, Revision,
    UiIpcEventPlugin, UiStatePlugin, UiStateWrite,
};
use vmux_manifest::manifest::ManifestPlugin;
use vmux_vm::{Phase, Settings, Status};

use crate::ContainerPlugin;
use crate::control::{Busy, ControlPlugin, ControlSet};
use crate::event::{
    ContainerEntry, ContainerLogsRequest, ContainerSettingsRequest, ContainerStartRequest,
    ContainerStopRequest, ContainerUiState,
};
use crate::inventory::{Entry, EntryRow, Inventory, InventoryPlugin, Output};
use crate::platform::{
    ContainerEnvConfig, DiscoveredContainerRuntime, PlatformContainerUiPlugin,
    SUPPORTS_CONTAINER_VM,
};

use self::completion::HostCompletionPlugin;
use self::explorer::ExplorerPlugin;
use self::input::HostInputPlugin;
use self::lifecycle::EngineLifecyclePlugin;

mod completion;
mod explorer;
mod explorer_query;
mod input;
mod lifecycle;
#[cfg(test)]
mod tests;

struct ProcessContainerEnv;

impl From<ProcessContainerEnv> for ContainerEnvConfig {
    fn from(_: ProcessContainerEnv) -> Self {
        let mut config = Self {
            home_dir: vmux_path::UserHome::current().map(PathBuf::from),
            ..Self::default()
        };
        for (key, value) in env::vars() {
            match key.as_str() {
                "DOCKER_HOST" => config.docker_host = Some(value),
                "XDG_RUNTIME_DIR" => config.xdg_runtime_dir = Some(value),
                "USERPROFILE" => config.user_profile = Some(value),
                "LOCALAPPDATA" => config.local_app_data = Some(value),
                _ => {}
            }
        }
        config
    }
}

impl Plugin for ContainerPlugin {
    fn build(&self, app: &mut App) {
        if !app.world().contains_resource::<ContainerEnvConfig>() {
            app.insert_resource(ContainerEnvConfig::from(ProcessContainerEnv));
        }
        app.add_plugins(ManifestPlugin::new(crate::Feature::MANIFEST))
            .add_plugins((
                PageManifestPlugin::new(Self::manifest())
                    .hosted(HostedPage::page(Self::url(), "VM")),
                PageManifestPlugin::new(crate::Docker::manifest())
                    .hosted(HostedPage::page(crate::Docker::url(), "Docker")),
                PageManifestPlugin::new(crate::Containers::manifest())
                    .hosted(HostedPage::subtree(crate::Containers::url(), "Containers")),
            ))
            .add_plugins(UiStatePlugin::<ContainerUiState>::default())
            .add_plugins(UiIpcEventPlugin::<(
                ContainerStartRequest,
                ContainerStopRequest,
                ContainerLogsRequest,
                ContainerSettingsRequest,
            )>::default())
            .add_plugins((ControlPlugin, InventoryPlugin))
            .configure_sets(
                Update,
                (
                    ControlSet::Complete,
                    ContainerSet::Inspect,
                    ContainerSet::Inventory,
                    ContainerSet::Project,
                )
                    .chain(),
            )
            .add_plugins((
                PageHydrationPlugin::<ContainerPlugin> {
                    routes: vec![
                        (Self::url(), false),
                        (crate::Docker::url(), false),
                        (crate::Containers::url(), true),
                    ],
                    marker: PhantomData,
                },
                PlatformContainerUiPlugin {
                    vm: true,
                    explorer: false,
                },
                HostInputPlugin,
                HostCompletionPlugin,
                EngineLifecyclePlugin,
                ExplorerPlugin,
            ))
            .configure_sets(
                Update,
                PageHydrationSet::Complete.before(ContainerSet::Inspect),
            )
            .add_systems(
                Update,
                detect_existing_view.in_set(PageHydrationSet::Detect),
            )
            .add_systems(
                Update,
                (hydrate_engine, ApplyDeferred)
                    .chain()
                    .in_set(PageHydrationSet::Hydrate),
            )
            .add_systems(Update, project.in_set(ContainerSet::Project));
        if app
            .world_mut()
            .query::<&Source>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut()
                .spawn((Name::new("Container settings source"), Source::default()));
        }
    }
}

#[derive(Component)]
pub(crate) struct EngineView;

#[derive(Component)]
pub(crate) struct PageView;

#[derive(Component)]
struct Inspected;

#[derive(Component)]
struct Opened;

#[derive(Component)]
pub(crate) struct Observed(pub(crate) Status);

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ContainerSet {
    Inspect,
    Inventory,
    Project,
}

#[derive(Component)]
struct NextInspection(Instant);

#[derive(Component)]
struct InspectTask {
    settings: Settings,
    revision: Revision,
    task: Task<Status>,
}

#[derive(Component, Default)]
struct Logs(String);

#[derive(Component, Default)]
struct LastError {
    message: String,
    completion: Option<TypeId>,
}

#[derive(Component, Default)]
struct ConfigurationRevision(u64);

#[derive(Component)]
struct Source(PathBuf);

impl Default for Source {
    fn default() -> Self {
        Self(
            vmux_profile::Paths::current()
                .storage()
                .container_settings(),
        )
    }
}

fn detect_existing_view(
    pages: Query<Entity, With<PageView>>,
    engines: Query<(), With<EngineView>>,
    mut hydration: Single<&mut PageHydration<ContainerPlugin>>,
) {
    if hydration.state != PageHydrationState::Dormant {
        return;
    }
    if !engines.is_empty() {
        hydration.state = PageHydrationState::Active;
        return;
    }
    if let Some(page) = pages.iter().next() {
        hydration.state = PageHydrationState::Hydrating;
        hydration.first_page = Some(page);
    }
}

fn hydrate_engine(
    hydration: Single<&PageHydration<ContainerPlugin>>,
    engines: Query<(), With<EngineView>>,
    source: Single<&Source>,
    env_config: Res<ContainerEnvConfig>,
    clock: Option<Res<Clock>>,
    mut completed: MessageWriter<PageHydrationCompleted<ContainerPlugin>>,
    mut commands: Commands,
) {
    if hydration.state != PageHydrationState::Hydrating {
        return;
    }
    if !engines.is_empty() {
        completed.write(PageHydrationCompleted {
            marker: PhantomData,
        });
        return;
    }
    let directory = source.0.parent().map(Path::to_path_buf).unwrap_or_default();
    let default_share = match env_config.home_dir.clone() {
        Some(path) => path,
        None => vmux_profile::Paths::current().projects(),
    };
    let (settings, error) = match Settings::try_from(source.0.as_path()) {
        Ok(settings) => (Some(settings), String::new()),
        Err(error) if error.kind() == ErrorKind::NotFound => (
            Some(Settings::from((directory.clone(), default_share))),
            String::new(),
        ),
        Err(error) => (
            None,
            format!("load VM configuration {}: {error}", source.0.display()),
        ),
    };
    let socket = if SUPPORTS_CONTAINER_VM {
        directory.join("docker.sock")
    } else {
        DiscoveredContainerRuntime::from(&*env_config)
            .0
            .map(|runtime| PathBuf::from(runtime.endpoint))
            .unwrap_or_else(|| directory.join("docker.sock"))
    };
    let status = Status {
        running: false,
        docker_ready: false,
        socket,
        log: directory.join("engine.log"),
        phase: if settings.is_some() {
            Phase::Created
        } else {
            Phase::Failed
        },
        failure: (!error.is_empty()).then_some(error.clone()),
    };
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    let mut entity = commands.spawn((
        Name::new("Container engine view"),
        EngineView,
        Observed(status),
        NextInspection(now),
        Logs::default(),
        LastError {
            message: error,
            completion: None,
        },
        ConfigurationRevision::default(),
        Revision::default(),
    ));
    if let Some(settings) = settings {
        entity.insert(settings);
    }
    completed.write(PageHydrationCompleted {
        marker: PhantomData,
    });
}

fn project(
    pages: Populated<
        (
            Entity,
            Option<&Output>,
            &Revision,
            &LastError,
            Option<&vmux_ecs::UiState<ContainerUiState>>,
        ),
        With<PageView>,
    >,
    engines: Query<
        (
            Option<&Settings>,
            &Observed,
            &Logs,
            &LastError,
            Option<&Busy>,
            Entity,
            Option<&Inventory>,
            &ConfigurationRevision,
            &Revision,
        ),
        With<EngineView>,
    >,
    entries: Query<EntryRow, With<Entry>>,
    mut commands: Commands,
) {
    let Ok((settings, observed, logs, error, busy, engine, inventory, revision, engine_revision)) =
        engines.single()
    else {
        return;
    };
    let phase = match observed.0.phase {
        Phase::Created => "created",
        Phase::NetworkStarting => "network",
        Phase::DockerStarting => "docker",
        Phase::Ready => "ready",
        Phase::Stopping => "stopping",
        Phase::Stopped => "stopped",
        Phase::Failed => "failed",
    };
    let mut containers: Vec<ContainerEntry> = entries
        .iter()
        .filter(|row| row.parent.parent() == engine)
        .map(ContainerEntry::from)
        .collect();
    containers.sort_by(|left, right| {
        left.project
            .cmp(&right.project)
            .then_with(|| left.name.cmp(&right.name))
    });
    if !(observed.0.docker_ready || observed.0.running && observed.0.phase == Phase::Ready) {
        for container in &mut containers {
            container.state = "exited".into();
            container.status.clear();
        }
    }
    let snapshot = ContainerUiState {
        supported: SUPPORTS_CONTAINER_VM,
        running: observed.0.running,
        ready: observed.0.docker_ready,
        busy: busy.is_some(),
        phase: phase.into(),
        data_directory: settings
            .map(|settings| settings.directory.to_string_lossy().into_owned())
            .unwrap_or_default(),
        shared_directory: settings
            .map(|settings| settings.shared_directory.to_string_lossy().into_owned())
            .unwrap_or_default(),
        cpus: settings.map_or(0, |settings| settings.cpus),
        memory_mib: settings.map_or(0, |settings| settings.memory_mib),
        socket: observed.0.socket.to_string_lossy().into_owned(),
        error: if error.message.is_empty() {
            observed.0.failure.clone().unwrap_or_default()
        } else {
            error.message.clone()
        },
        logs: logs.0.clone(),
        inventory_ready: inventory.is_some_and(|inventory| inventory.ready),
        inventory_error: inventory
            .map(|inventory| inventory.error.clone())
            .unwrap_or_default(),
        engine_revision: engine_revision.0,
        inventory_revision: inventory.map_or(0, |inventory| inventory.revision.0),
        containers,
        log_id: String::new(),
        container_logs: String::new(),
        container_log_error: String::new(),
        container_logs_ready: false,
        configuration_revision: revision.0,
        starting: busy.is_some_and(|busy| busy.starting) && !observed.0.docker_ready,
        stopping: busy.is_some_and(|busy| busy.stopping),
        control_revision: 0,
        control_error: String::new(),
    };
    for (page, output, completed, page_error, published) in &pages {
        let mut snapshot = snapshot.clone();
        snapshot.control_revision = completed.0;
        snapshot.control_error = page_error.message.clone();
        if !page_error.message.is_empty() {
            snapshot.error = page_error.message.clone();
        }
        if let Some(output) = output {
            snapshot.log_id = output.id.clone();
            snapshot.container_logs = output.text.clone();
            snapshot.container_log_error = output.error.clone();
            snapshot.container_logs_ready = output.ready;
        }
        if published.and_then(|state| state.retained.as_ref()) == Some(&snapshot) {
            continue;
        }
        commands.trigger(UiStateWrite::<ContainerUiState>::from_event(
            page, &snapshot,
        ));
    }
}
