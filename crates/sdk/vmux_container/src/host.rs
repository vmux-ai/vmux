use std::any::TypeId;
use std::io::ErrorKind;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::time::Instant;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::Task;
use vmux_ecs::time::Clock;
use vmux_ecs::{
    FeatureHydrationPlugin, PageHydration, PageHydrationCompleted, PageHydrationSet,
    PageHydrationState, Revision,
};
use vmux_path::{EnvText, UserHome};
use vmux_vm::{Phase, Settings, Status};

use crate::control::{Busy, ControlPlugin, ControlSet};
use crate::inventory::{EntryRow, Inventory, InventoryPlugin, Output, Record};
use crate::platform::{DiscoveredContainerRuntime, EnvConfig, SUPPORTS_CONTAINER_VM};
use crate::{
    ConfigureEngineRequest, ContainerPlugin, Entry, HttpDraftRequest, HttpSendRequest,
    HttpTabRequest, InspectRequest, LogFilterRequest, ReadEngineLogsRequest,
    RemoveContainersRequest, RestartContainersRequest, Snapshot, SqlDraftRequest, SqlRunRequest,
    StartContainersRequest, StartEngineRequest, StopContainersRequest, StopEngineRequest,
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

impl From<ProcessContainerEnv> for EnvConfig {
    fn from(_: ProcessContainerEnv) -> Self {
        Self {
            docker_host: EnvText::from("DOCKER_HOST").0,
            xdg_runtime_dir: EnvText::from("XDG_RUNTIME_DIR").0,
            home_dir: UserHome::current().map(PathBuf::from),
            user_profile: EnvText::from("USERPROFILE").0,
            local_app_data: EnvText::from("LOCALAPPDATA").0,
        }
    }
}

pub(crate) struct HostPlugin;

impl Plugin for HostPlugin {
    fn build(&self, app: &mut App) {
        if !app.world().contains_resource::<EnvConfig>() {
            app.insert_resource(EnvConfig::from(ProcessContainerEnv));
        }
        app.add_plugins((
            FeatureHydrationPlugin::<ContainerPlugin>::default(),
            ControlPlugin,
            InventoryPlugin,
        ))
        .add_message::<StartEngineRequest>()
        .add_message::<StopEngineRequest>()
        .add_message::<ReadEngineLogsRequest>()
        .add_message::<ConfigureEngineRequest>()
        .add_message::<InspectRequest>()
        .add_message::<StartContainersRequest>()
        .add_message::<StopContainersRequest>()
        .add_message::<RestartContainersRequest>()
        .add_message::<RemoveContainersRequest>()
        .add_message::<LogFilterRequest>()
        .add_message::<HttpDraftRequest>()
        .add_message::<HttpSendRequest>()
        .add_message::<HttpTabRequest>()
        .add_message::<SqlDraftRequest>()
        .add_message::<SqlRunRequest>()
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
        .configure_sets(
            Update,
            PageHydrationSet::Complete.before(ContainerSet::Inspect),
        )
        .add_plugins((
            HostInputPlugin,
            HostCompletionPlugin,
            EngineLifecyclePlugin,
            ExplorerPlugin,
        ))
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

#[derive(Component, Default)]
pub struct Session;

#[derive(Component, Default)]
pub struct HttpSession;

#[derive(Component, Default)]
pub struct SqlSession;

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
pub(crate) struct LastError {
    pub(crate) message: String,
    pub(crate) completion: Option<TypeId>,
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
    pages: Query<Entity, With<Session>>,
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
    env_config: Res<EnvConfig>,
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
            Option<&Revision>,
            Option<&LastError>,
            Option<&Snapshot>,
        ),
        With<Session>,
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
    entries: Query<EntryRow, With<Record>>,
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
    let mut containers: Vec<Entry> = entries
        .iter()
        .filter(|row| row.parent.parent() == engine)
        .map(Entry::from)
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
    let snapshot = Snapshot {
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
        snapshot.control_revision = completed.map_or(0, |revision| revision.0);
        if let Some(page_error) = page_error {
            snapshot.control_error = page_error.message.clone();
            if !page_error.message.is_empty() {
                snapshot.error = page_error.message.clone();
            }
        }
        if let Some(output) = output {
            snapshot.log_id = output.id.clone();
            snapshot.container_logs = output.text.clone();
            snapshot.container_log_error = output.error.clone();
            snapshot.container_logs_ready = output.ready;
        }
        if published == Some(&snapshot) {
            continue;
        }
        commands.entity(page).insert(snapshot);
    }
}
