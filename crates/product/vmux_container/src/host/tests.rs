use std::fs;
use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use rkyv::rancor;
use vmux_api::{BinEvent, UiEventPermissions};
use vmux_ecs::page::PageReady;
use vmux_ecs::{KeyboardOwner, PageMetadata, Revision, UiEvent, UiStateWrite};
use vmux_test::{Driver, TempDir, TestCorePlugins};
use vmux_vm::{EngineStartup, Phase, Settings, Status};

use crate::ContainerPlugin;
use crate::control::{Configured, Finished, LogText, Started};
use crate::event::{ContainerSettingsRequest, ContainerStartRequest, ContainerUiState};

use crate::inventory::CachedInventoryDocument;
use vmux_ecs::page::HostsPage;
use vmux_ecs::{PageHydration, PageHydrationState};
use vmux_store::{DocumentStoreConfig, DocumentStorePhase, DocumentStoreState};

use super::{
    ConfigurationRevision, EngineView, InspectTask, LastError, Logs, Observed, PageView, Source,
};

fn container_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        TestCorePlugins,
        vmux_job::JobsPlugin,
        vmux_manifest::RegistryPlugin,
        ContainerPlugin,
    ));
    app
}

#[test]
fn unreadable_configuration_is_visible_and_cannot_start_or_overwrite_an_engine() {
    let directory = TempDir::new("vc").unwrap();
    let bytes = b"invalid persisted settings";
    let config = directory.write_file("settings.ron", bytes).unwrap();
    let mut app = container_app();
    app.world_mut()
        .query::<&mut Source>()
        .single_mut(app.world_mut())
        .unwrap()
        .0 = config.clone();
    app.world_mut().run_schedule(Startup);
    let page = app
        .world_mut()
        .spawn((
            PageView,
            PageMetadata {
                url: crate::Containers::url().into(),
                ..Default::default()
            },
            Revision::default(),
            LastError::default(),
            KeyboardOwner,
            PageReady {},
            vmux_ecs::UiIpcGeneration(1),
            vmux_ecs::UiIpcNavigationRevision(1),
            vmux_ecs::UiIpcEpoch(1),
            vmux_ecs::UiIpcReady,
        ))
        .id();
    app.world_mut().spawn(UiEventPermissions {
        url: crate::Containers::url(),
        owns_subtree: true,
        permissions: &[ContainerUiState::PERMISSION],
    });
    for _ in 0..5 {
        app.world_mut().run_schedule(Update);
        app.world_mut().run_schedule(Last);
    }
    let state = (app
        .world()
        .get::<vmux_ecs::UiState<ContainerUiState>>(page)
        .unwrap())
    .retained
    .as_ref()
    .unwrap();
    assert!(state.error.contains("load VM configuration"));
    assert!(state.data_directory.is_empty());
    app.world_mut().trigger(UiEvent {
        page,
        payload: ContainerStartRequest {},
    });
    app.world_mut().trigger(UiEvent {
        page,
        payload: crate::event::ContainerChangeStartRequest {
            ids: vec!["aaaaaaaaaaaa".into()],
        },
    });
    app.world_mut().run_schedule(Update);
    app.world_mut().run_schedule(Last);
    assert!(
        app.world_mut()
            .query_filtered::<&Settings, With<EngineView>>()
            .iter(app.world())
            .next()
            .is_none()
    );
    assert!(
        app.world_mut()
            .query::<&vmux_ecs::Operation>()
            .iter(app.world())
            .next()
            .is_none()
    );
    assert_eq!(fs::read(config).unwrap(), bytes);
}

#[test]
fn typed_configuration_persists_and_projects_the_accepted_operation() {
    let directory = TempDir::new("vc").unwrap();
    let mut settings = Settings::from((directory.join("engine"), directory.path()));
    settings.cpus = 1;
    let settings = EngineStartup::try_from(&settings).unwrap().0;
    let mut app = container_app();
    let engine = app
        .world_mut()
        .spawn((
            EngineView,
            Observed(Status::from(&settings)),
            settings.clone(),
            Logs::default(),
            LastError::default(),
            ConfigurationRevision::default(),
            Revision::default(),
        ))
        .id();
    let page = app
        .world_mut()
        .spawn((PageView, Revision::default(), LastError::default()))
        .id();
    app.world_mut().trigger(UiEvent {
        page,
        payload: ContainerSettingsRequest {
            shared_directory: directory.path().display().to_string(),
            cpus: 2,
            memory_mib: 2048,
        },
    });
    Driver(&mut app)
        .drive_until(Duration::from_secs(3), |world| {
            world.get::<ConfigurationRevision>(engine).unwrap().0 != 0
        })
        .expect("configuration did not complete");
    let persisted = Settings::try_from(settings.directory.join("settings.ron").as_path()).unwrap();
    assert_eq!(persisted.cpus, 2);
    assert_eq!(persisted.memory_mib, 2048);
    assert_eq!(app.world().get::<Settings>(engine).unwrap(), &persisted);
    assert_eq!(app.world().get::<Revision>(page).unwrap().0, 1);
    assert!(
        app.world()
            .get::<LastError>(page)
            .unwrap()
            .message
            .is_empty()
    );
    assert_eq!(
        app.world_mut()
            .query::<&Configured>()
            .iter(app.world())
            .count(),
        1
    );
}

#[test]
fn log_retry_clears_its_failure_and_preserves_other_completion_errors() {
    for interrupted in [false, true] {
        let directory = TempDir::new("vc").unwrap();
        let settings = Settings::from((directory.path(), directory.path()));
        let mut app = container_app();
        let engine = app
            .world_mut()
            .spawn((
                EngineView,
                Observed(Status::from(&settings)),
                settings,
                Logs::default(),
                LastError::default(),
                ConfigurationRevision::default(),
                Revision::default(),
            ))
            .id();
        let page = app
            .world_mut()
            .spawn((PageView, Revision::default(), LastError::default()))
            .id();
        app.world_mut().trigger(Finished::<LogText> {
            entity: engine,
            requester: page,
            result: Err("read failed".into()),
            mutates: false,
        });
        assert_eq!(
            app.world().get::<LastError>(engine).unwrap().message,
            "read failed"
        );
        if interrupted {
            app.world_mut().trigger(Finished::<Started> {
                entity: engine,
                requester: page,
                result: Err("read failed".into()),
                mutates: false,
            });
        }
        app.world_mut().trigger(Finished::<LogText> {
            entity: engine,
            requester: page,
            result: Ok(LogText("current logs".into())),
            mutates: false,
        });
        assert_eq!(app.world().get::<Logs>(engine).unwrap().0, "current logs");
        assert_eq!(
            app.world().get::<LastError>(engine).unwrap().message,
            if interrupted { "read failed" } else { "" }
        );
        assert!(
            app.world()
                .get::<LastError>(page)
                .unwrap()
                .message
                .is_empty()
        );
    }
}

#[derive(Resource, Default)]
struct Delivery {
    writes: usize,
    frames: Vec<ContainerUiState>,
}

fn record_write(_: On<UiStateWrite<ContainerUiState>>, mut delivery: ResMut<Delivery>) {
    delivery.writes += 1;
}

fn record_frame(event: On<vmux_ecs::UiEmitEvent>, mut delivery: ResMut<Delivery>) {
    if event.event().id != ContainerUiState::id() {
        return;
    }
    event.event().receipt.mark_delivered();
    let frame = rkyv::from_bytes::<
        vmux_api::UiStateFrame<ContainerUiState, <ContainerUiState as vmux_api::UiState>::Update>,
        rancor::Error,
    >(event.event().payload.as_ref())
    .unwrap();
    let previous = delivery.frames.last().cloned();
    let state = match frame {
        vmux_api::UiStateFrame::Snapshot(state) => state,
        vmux_api::UiStateFrame::Updates(updates) => {
            <ContainerUiState as vmux_api::UiState>::from_updates(previous, updates)
        }
    };
    delivery.frames.push(state);
}

#[test]
fn idle_projection_sleeps_but_changes_and_page_ready_deliver_current_state() {
    let mut app = container_app();
    app.add_message::<AppExit>()
        .init_resource::<Delivery>()
        .add_observer(record_write)
        .add_observer(record_frame);
    let directory = TempDir::new("vc").unwrap();
    let settings = Settings::from((directory.path(), directory.path()));
    let engine = app
        .world_mut()
        .spawn((
            EngineView,
            settings.clone(),
            Observed(Status {
                running: false,
                docker_ready: false,
                socket: vmux_vm::SettingsPaths::from(&settings).socket,
                log: vmux_vm::SettingsPaths::from(&settings).log,
                phase: Phase::Stopped,
                failure: None,
            }),
            Logs::default(),
            LastError::default(),
            ConfigurationRevision::default(),
            Revision::default(),
        ))
        .id();
    let page = app
        .world_mut()
        .spawn((
            PageView,
            PageMetadata {
                url: crate::Containers::url().into(),
                ..Default::default()
            },
            Revision::default(),
            LastError::default(),
            vmux_ecs::UiIpcGeneration(1),
            vmux_ecs::UiIpcNavigationRevision(1),
            vmux_ecs::UiIpcEpoch(1),
            vmux_ecs::UiIpcReady,
        ))
        .id();
    app.world_mut().spawn(UiEventPermissions {
        url: crate::Containers::url(),
        owns_subtree: true,
        permissions: &[ContainerUiState::PERMISSION],
    });
    app.world_mut().run_schedule(Update);
    app.world_mut().run_schedule(Last);
    assert_eq!(app.world().resource::<Delivery>().writes, 1);
    assert_eq!(app.world().resource::<Delivery>().frames.len(), 1);
    for _ in 0..20 {
        app.world_mut().run_schedule(Update);
        app.world_mut().run_schedule(Last);
    }
    assert_eq!(app.world().resource::<Delivery>().writes, 1);
    assert_eq!(app.world().resource::<Delivery>().frames.len(), 1);
    app.world_mut().get_mut::<Observed>(engine).unwrap().0.phase = Phase::DockerStarting;
    app.world_mut().run_schedule(Update);
    app.world_mut().run_schedule(Last);
    assert_eq!(app.world().resource::<Delivery>().writes, 2);
    assert_eq!(app.world().resource::<Delivery>().frames[1].phase, "docker");
    app.world_mut().get_mut::<LastError>(page).unwrap().message = "start refused".into();
    app.world_mut().run_schedule(Update);
    app.world_mut().run_schedule(Last);
    assert_eq!(app.world().resource::<Delivery>().writes, 3);
    assert_eq!(
        app.world().resource::<Delivery>().frames[2].control_error,
        "start refused"
    );
    app.world_mut().trigger(vmux_ecs::UiPageReady { page });
    app.world_mut().run_schedule(Update);
    app.world_mut().run_schedule(Last);
    assert_eq!(app.world().resource::<Delivery>().writes, 3);
    let delivery = app.world().resource::<Delivery>();
    assert_eq!(delivery.frames.len(), 4);
    assert_eq!(delivery.frames[3], delivery.frames[2]);
}

#[test]
fn dormant_startup_defers_settings_inspection_and_inventory_until_first_open() {
    let directory = TempDir::new("vc-lazy").unwrap();
    let settings = Settings::from((directory.path(), directory.path()));
    let settings = EngineStartup::try_from(&settings).unwrap().0;
    let config_path = settings.directory.join("settings.ron");
    fs::write(
        directory.join("inventory.json"),
        r#"{"version":1,"containers":[{"id":"aaaaaaaaaaaa","name":"web","image":"nginx","state":"exited","status":"","project":"demo","service":"web","dependencies":[],"ports":[]}]}"#,
    )
    .unwrap();

    let mut app = container_app();
    app.world_mut()
        .query::<&mut Source>()
        .single_mut(app.world_mut())
        .unwrap()
        .0 = config_path;
    app.world_mut().run_schedule(Startup);

    app.world_mut().spawn((
        HostsPage,
        PageMetadata {
            url: "vmux://start/".into(),
            title: "Start".into(),
            ..Default::default()
        },
    ));
    for _ in 0..10 {
        app.world_mut().run_schedule(Update);
        app.world_mut().run_schedule(Last);
    }

    assert_eq!(
        app.world_mut()
            .query::<&PageHydration<ContainerPlugin>>()
            .single(app.world())
            .unwrap()
            .state,
        PageHydrationState::Dormant
    );
    assert_eq!(
        app.world_mut()
            .query::<&EngineView>()
            .iter(app.world())
            .count(),
        0
    );
    assert_eq!(
        app.world_mut()
            .query::<&InspectTask>()
            .iter(app.world())
            .count(),
        0
    );
    assert_eq!(
        app.world_mut()
            .query::<&DocumentStoreConfig<CachedInventoryDocument>>()
            .single(app.world())
            .unwrap()
            .path,
        None
    );
    assert_eq!(
        app.world_mut()
            .query::<&DocumentStoreState<CachedInventoryDocument>>()
            .single(app.world())
            .unwrap()
            .phase,
        DocumentStorePhase::Idle
    );

    app.world_mut().spawn((
        HostsPage,
        PageMetadata {
            url: crate::Containers::url().into(),
            title: "Containers".into(),
            ..Default::default()
        },
    ));
    Driver(&mut app)
        .drive_until(Duration::from_secs(3), |world| {
            world.iter_entities().any(|entity| {
                entity
                    .get::<DocumentStoreState<CachedInventoryDocument>>()
                    .is_some_and(|state| state.phase == DocumentStorePhase::Ready)
            })
        })
        .expect("cached container inventory should hydrate after first page open");

    assert_eq!(
        app.world_mut()
            .query::<&PageHydration<ContainerPlugin>>()
            .single(app.world())
            .unwrap()
            .state,
        PageHydrationState::Active
    );
    assert_eq!(
        app.world_mut()
            .query::<&EngineView>()
            .iter(app.world())
            .count(),
        1
    );
    assert!(
        app.world_mut()
            .query::<&DocumentStoreConfig<CachedInventoryDocument>>()
            .single(app.world())
            .unwrap()
            .path
            .is_some()
    );
}
