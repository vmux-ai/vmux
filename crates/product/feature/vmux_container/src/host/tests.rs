use std::time::{Duration, Instant};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::{BinEvent, UiEventPermissions};
use vmux_ecs::page::PageReady;
use vmux_ecs::{KeyboardOwner, PageMetadata, Revision, UiEvent, UiStateWrite};
use vmux_vm::{EngineClient, Phase, Settings, Status};

use crate::ContainerPlugin;
use crate::control::{Configured, Finished, LogText, Started};
use crate::event::{ContainerSettingsRequest, ContainerStartRequest, ContainerUiState};

use super::{ConfigurationRevision, EngineView, LastError, Logs, Observed, PageView, Source};

#[test]
fn unreadable_configuration_is_visible_and_cannot_start_or_overwrite_an_engine() {
    let directory = tempfile::tempdir().unwrap();
    let config = directory.path().join("settings.ron");
    let bytes = b"invalid persisted settings";
    std::fs::write(&config, bytes).unwrap();
    let mut app = App::new();
    app.add_plugins((
        vmux_ecs::time::TimePlugin,
        vmux_ecs::OperationPlugin,
        vmux_job::JobsPlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_feature::RegistryPlugin,
        ContainerPlugin,
    ))
    .insert_resource(Source(config.clone()));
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
    assert_eq!(std::fs::read(config).unwrap(), bytes);
}

#[test]
fn typed_configuration_persists_and_projects_the_accepted_operation() {
    let directory = tempfile::tempdir().unwrap();
    let mut settings = Settings::new(directory.path().join("engine"), directory.path());
    settings.cpus = 1;
    let settings = EngineClient::new(settings).configure().unwrap();
    let mut app = App::new();
    app.add_plugins((
        vmux_ecs::time::TimePlugin,
        vmux_ecs::OperationPlugin,
        vmux_job::JobsPlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_feature::RegistryPlugin,
        ContainerPlugin,
    ));
    let engine = app
        .world_mut()
        .spawn((
            EngineView,
            Observed(EngineClient::new(settings.clone()).status()),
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
    let deadline = Instant::now() + Duration::from_secs(3);
    while app.world().get::<ConfigurationRevision>(engine).unwrap().0 == 0 {
        assert!(Instant::now() < deadline, "configuration did not complete");
        app.world_mut().run_schedule(Update);
        std::thread::sleep(Duration::from_millis(1));
    }
    let persisted = Settings::load(&settings.directory.join("settings.ron")).unwrap();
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
        let directory = tempfile::tempdir().unwrap();
        let settings = Settings::new(directory.path(), directory.path());
        let mut app = App::new();
        app.add_plugins((
            vmux_ecs::time::TimePlugin,
            vmux_ecs::OperationPlugin,
            vmux_job::JobsPlugin,
            vmux_ecs::UiIpcPlugin,
            vmux_feature::RegistryPlugin,
            ContainerPlugin,
        ));
        let engine = app
            .world_mut()
            .spawn((
                EngineView,
                Observed(EngineClient::new(settings.clone()).status()),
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
        vmux_api::UiStateFrame<ContainerUiState, ContainerUiState>,
        rkyv::rancor::Error,
    >(event.event().payload.bytes())
    .unwrap();
    let state = match frame {
        vmux_api::UiStateFrame::Snapshot(state) => state,
        vmux_api::UiStateFrame::Updates(mut states) => states.pop().unwrap(),
    };
    delivery.frames.push(state);
}

#[test]
fn idle_projection_sleeps_but_changes_and_page_ready_deliver_current_state() {
    let mut app = App::new();
    app.add_plugins((
        vmux_ecs::time::TimePlugin,
        vmux_ecs::OperationPlugin,
        vmux_job::JobsPlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_feature::RegistryPlugin,
        ContainerPlugin,
    ))
    .add_message::<AppExit>()
    .init_resource::<Delivery>()
    .add_observer(record_write)
    .add_observer(record_frame);
    let directory = tempfile::tempdir().unwrap();
    let settings = Settings::new(directory.path(), directory.path());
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
