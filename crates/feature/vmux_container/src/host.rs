use std::path::PathBuf;
use std::time::Instant;

use bevy::prelude::*;
use bevy::tasks::Task;
use bevy_cef::prelude::UiEventPlugin;
use vmux_ecs::page::HostedPage;
use vmux_ecs::{Revision, UiStatePlugin, UiStateWrite};
use vmux_feature::manifest::FeaturePlugin;
use vmux_vm::{Phase, Settings, Status};

use crate::ContainerPlugin;
use crate::control::{Busy, ControlPlugin, ControlSet};
use crate::event::{
    ContainerLogsRequest, ContainerSettingsRequest, ContainerStartRequest, ContainerStopRequest,
    ContainerUiState,
};
use crate::inventory::{Catalog, Inventory, InventoryPlugin, Output};

use self::completion::HostCompletionPlugin;
use self::input::HostInputPlugin;
use self::lifecycle::EngineLifecyclePlugin;

mod completion;
mod input;
mod lifecycle;
#[cfg(test)]
mod tests;

impl Plugin for ContainerPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Source>()
            .add_plugins(FeaturePlugin::<crate::Feature>::default())
            .add_plugins((
                Self::manifest()
                    .plugin()
                    .hosted(HostedPage::page(Self::url(), "VM")),
                crate::Docker::manifest()
                    .plugin()
                    .hosted(HostedPage::page(crate::Docker::url(), "Docker")),
                crate::Containers::manifest()
                    .plugin()
                    .hosted(HostedPage::subtree(crate::Containers::url(), "Containers")),
            ))
            .add_plugins(UiStatePlugin::<ContainerUiState>::default())
            .add_plugins(UiEventPlugin::<(
                ContainerStartRequest,
                ContainerStopRequest,
                ContainerLogsRequest,
                ContainerSettingsRequest,
            )>::default());
        if !app.is_plugin_added::<ControlPlugin>() {
            app.add_plugins(ControlPlugin);
        }
        app.add_plugins(InventoryPlugin).configure_sets(
            Update,
            (
                ControlSet::Complete,
                ContainerSet::Inspect,
                ContainerSet::Inventory,
                ContainerSet::Project,
            )
                .chain(),
        );
        #[cfg(ui)]
        app.add_plugins((
            crate::ui::VmPage::plugin(),
            crate::ui::DockerPage::plugin(),
            crate::ui::ContainerPage::plugin(),
        ));
        app.add_plugins((HostInputPlugin, HostCompletionPlugin, EngineLifecyclePlugin))
            .add_systems(Startup, spawn)
            .add_systems(Update, project.in_set(ContainerSet::Project));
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
    completion: Option<std::any::TypeId>,
}

impl LastError {
    fn clear(&mut self) {
        self.message.clear();
        self.completion = None;
    }

    fn failed<R: 'static>(&mut self, error: &str) {
        self.message = error.into();
        self.completion = Some(std::any::TypeId::of::<R>());
    }

    fn resolved<R: 'static>(&mut self) {
        if self.completion == Some(std::any::TypeId::of::<R>()) {
            self.clear();
        }
    }
}

#[derive(Component, Default)]
struct ConfigurationRevision(u64);

#[derive(Resource)]
struct Source(PathBuf);

impl Default for Source {
    fn default() -> Self {
        Self(
            vmux_profile::ProfilePaths::current()
                .shared_data()
                .join("containers/settings.json"),
        )
    }
}

fn spawn(source: Res<Source>, mut commands: Commands) {
    let directory = source
        .0
        .parent()
        .expect("VM configuration parent")
        .to_path_buf();
    let (settings, error) = match Settings::load(&source.0) {
        Ok(settings) => (Some(settings), String::new()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => (
            Some(Settings::new(
                directory.clone(),
                EngineView::default_share(),
            )),
            String::new(),
        ),
        Err(error) => (
            None,
            format!("load VM configuration {}: {error}", source.0.display()),
        ),
    };
    let status = Status {
        running: false,
        docker_ready: false,
        socket: directory.join("docker.sock"),
        log: directory.join("engine.log"),
        phase: if settings.is_some() {
            Phase::Created
        } else {
            Phase::Failed
        },
        failure: (!error.is_empty()).then_some(error.clone()),
    };
    let mut entity = commands.spawn((
        Name::new("Container engine view"),
        EngineView,
        Observed(status),
        NextInspection(Instant::now()),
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
}

impl EngineView {
    fn default_share() -> PathBuf {
        match std::env::var_os("HOME") {
            Some(path) => PathBuf::from(path),
            None => vmux_profile::ProfilePaths::current().projects(),
        }
    }
}

type ProjectedEngines<'w, 's> = Query<
    'w,
    's,
    (
        Option<&'static Settings>,
        &'static Observed,
        &'static Logs,
        &'static LastError,
        Option<&'static Busy>,
        Entity,
        Option<&'static Inventory>,
        &'static ConfigurationRevision,
        &'static Revision,
    ),
    With<EngineView>,
>;

type ProjectedPages<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Option<&'static Output>,
        &'static Revision,
        &'static LastError,
        Option<&'static vmux_ecs::UiState<ContainerUiState>>,
    ),
    With<PageView>,
>;

fn project(
    pages: ProjectedPages,
    engines: ProjectedEngines,
    catalog: Catalog,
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
    let mut containers = catalog.snapshot(engine);
    if !(observed.0.docker_ready || observed.0.running && observed.0.phase == Phase::Ready) {
        for container in &mut containers {
            container.state = "exited".into();
            container.status.clear();
        }
    }
    let snapshot = ContainerUiState {
        supported: cfg!(all(target_os = "macos", target_arch = "aarch64")),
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
        starting: busy.is_some_and(Busy::starting) && !observed.0.docker_ready,
        stopping: busy.is_some_and(Busy::stopping),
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
        if published.and_then(vmux_ecs::UiState::current) == Some(&snapshot) {
            continue;
        }
        commands.trigger(UiStateWrite::<ContainerUiState>::from_event(
            page, &snapshot,
        ));
    }
}
