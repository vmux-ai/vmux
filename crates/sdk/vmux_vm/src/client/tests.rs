use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::fs as unix_fs;
use std::os::unix::net::UnixListener;
use std::process::Command;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use super::*;
use crate::engine::{Phase, State};
use crate::platform::CancellableProcessExit;
use crate::{Settings, SettingsIo, SettingsPaths};
use vmux_job::process::ProcessAlive;
use vmux_test::TempDir;

#[test]
fn stopping_before_the_first_start_is_idempotent() {
    let directory = TempDir::new("vm").unwrap();
    let settings = Settings::from((directory.path().join("uninitialized"), directory.path()));
    EngineShutdown::try_from(&settings).unwrap();
    EngineShutdown::try_from(&settings).unwrap();
}

#[test]
fn stopping_owned_before_the_first_start_is_idempotent() {
    let directory = TempDir::new("vm").unwrap();
    let engine_dir = directory.path().join("uninitialized");
    let settings = Settings::from((engine_dir.clone(), directory.path()));
    let owner = Owner::from(directory.path().join("profile"));
    OwnedShutdown::try_from((&settings, &owner)).unwrap();
    OwnedShutdown::try_from((&settings, &owner)).unwrap();
    assert!(!engine_dir.exists());
}

#[test]
fn waiting_for_an_existing_supervisor_returns_when_it_has_stopped() {
    let directory = TempDir::new("vm").unwrap();
    let mut settings = Settings::from((directory.path().join("engine"), directory.path()));
    SettingsIo::try_from(&mut settings).unwrap();
    let owner = Owner::from(directory.path().join("profile"));
    let interrupt = owner.clone();
    let worker = thread::spawn(move || {
        thread::sleep(Duration::from_millis(100));
        interrupt.cancelled.store(true, Ordering::Release);
    });
    let error = EngineClient::from(settings)
        .wait_ready(None, &Preparation::from(Some(&owner)))
        .unwrap_err();
    assert_ne!(error.kind(), io::ErrorKind::Interrupted);
    assert!(error.to_string().contains("stopped during startup"));
    worker.join().unwrap();
}

#[test]
fn cancelling_one_operation_preserves_its_profile_and_quit_cancels_later_operations() {
    let directory = TempDir::new("vm").unwrap();
    let profile = Owner::from(directory.path().join("profile"));
    let first = Owner::from(&profile);
    first.cancelled.store(true, Ordering::Release);
    assert_eq!(
        <()>::try_from(&first).unwrap_err().kind(),
        io::ErrorKind::Interrupted
    );
    <()>::try_from(&profile).unwrap();
    let second = Owner::from(&profile);
    <()>::try_from(&second).unwrap();
    profile.cancelled.store(true, Ordering::Release);
    assert_eq!(
        <()>::try_from(&second).unwrap_err().kind(),
        io::ErrorKind::Interrupted
    );
}

#[test]
fn split_shutdown_acknowledgements_are_read_as_one_frame() {
    let directory = TempDir::new("vm").unwrap();
    let mut settings = Settings::from((directory.path().join("engine"), directory.path()));
    SettingsIo::try_from(&mut settings).unwrap();
    let listener = UnixListener::bind(SettingsPaths::from(&settings).control_socket).unwrap();
    let worker = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0; 5];
        stream.read_exact(&mut request).unwrap();
        assert_eq!(&request, b"STOP\n");
        stream.write_all(b"STOP").unwrap();
        thread::sleep(Duration::from_millis(10));
        stream.write_all(b"PING\n").unwrap();
    });
    EngineClient::from(settings).request_stop().unwrap();
    worker.join().unwrap();
}

#[test]
fn cancelling_preparation_kills_and_reaps_an_in_progress_child() {
    let temp = TempDir::new("vm").unwrap();
    let pid_path = temp.path().join("child.pid");
    let owner = Owner::from(temp.path().join("profile"));
    let running = owner.clone();
    let path = pid_path.clone();
    let worker = thread::spawn(move || {
        let mut command = Command::new("/bin/sh");
        command
            .args(["-c", "printf '%s' $$ > \"$1\"; sleep 30 & wait", "sh"])
            .arg(path);
        CancellableProcessExit::try_from((&Preparation::from(Some(&running)), &mut command))
            .map(|exit| exit.0)
    });
    let deadline = Instant::now() + Duration::from_secs(2);
    let pid: i32 = loop {
        if let Ok(value) = fs::read_to_string(&pid_path)
            && let Ok(pid) = value.parse()
        {
            break pid;
        }
        assert!(Instant::now() < deadline, "preparation child did not start");
        thread::sleep(Duration::from_millis(10));
    };
    owner.cancelled.store(true, Ordering::Release);
    assert_eq!(
        worker.join().unwrap().unwrap_err().kind(),
        io::ErrorKind::Interrupted
    );
    assert!(!ProcessAlive::from(pid).0);
}

#[test]
fn independent_stop_cancels_preparation_before_waiting_for_the_start_lease() {
    let temp = TempDir::new("vm").unwrap();
    let mut settings = Settings::from((temp.path().join("engine"), temp.path()));
    SettingsIo::try_from(&mut settings).unwrap();
    let client = EngineClient::from(settings.clone());
    let start = client.lock_named("start.lock").unwrap();
    let engine = client.lock().unwrap();
    fs::write(
        settings.directory.join("engine-state.json"),
        serde_json::to_vec(&State {
            phase: Phase::Ready,
            failure: None,
            owner: None,
        })
        .unwrap(),
    )
    .unwrap();
    let preparation =
        Preparation::try_from((Preparation::from(None), settings.directory.as_path())).unwrap();
    let pid_path = temp.path().join("child.pid");
    let path = pid_path.clone();
    let worker = thread::spawn(move || {
        let mut command = Command::new("/bin/sh");
        command
            .args(["-c", "printf '%s' $$ > \"$1\"; exec sleep 30", "sh"])
            .arg(path);
        let result = CancellableProcessExit::try_from((&preparation, &mut command)).map(|e| e.0);
        drop(engine);
        drop(start);
        result
    });
    let deadline = Instant::now() + Duration::from_secs(2);
    let pid: i32 = loop {
        if let Ok(value) = fs::read_to_string(&pid_path)
            && let Ok(pid) = value.parse()
        {
            break pid;
        }
        assert!(Instant::now() < deadline, "preparation child did not start");
        thread::sleep(Duration::from_millis(10));
    };
    EngineShutdown::try_from(&client.settings).unwrap();
    assert!(
        Instant::now() < deadline,
        "Stop waited for preparation instead of cancelling it"
    );
    assert_eq!(
        worker.join().unwrap().unwrap_err().kind(),
        io::ErrorKind::Interrupted
    );
    assert!(!ProcessAlive::from(pid).0);
    let retry =
        Preparation::try_from((Preparation::from(None), settings.directory.as_path())).unwrap();
    <()>::try_from(&retry).unwrap();
    EngineShutdown::try_from(&client.settings).unwrap();
    assert_eq!(
        <()>::try_from(&retry).unwrap_err().kind(),
        io::ErrorKind::Interrupted
    );
}

#[test]
fn independent_stop_cancels_readiness_before_the_control_socket_is_published() {
    let directory = TempDir::new("vm").unwrap();
    let mut settings = Settings::from((directory.path().join("engine"), directory.path()));
    SettingsIo::try_from(&mut settings).unwrap();
    let client = EngineClient::from(settings.clone());
    let start = client.lock_named("start.lock").unwrap();
    let engine = client.lock().unwrap();
    let preparation =
        Preparation::try_from((Preparation::from(None), settings.directory.as_path())).unwrap();
    let state_path = settings.directory.join("engine-state.json");
    let fallback = thread::spawn(move || {
        thread::sleep(Duration::from_secs(1));
        fs::write(
            state_path,
            serde_json::to_vec(&State {
                phase: Phase::Stopping,
                failure: None,
                owner: None,
            })
            .unwrap(),
        )
        .unwrap();
    });
    let (ready, waiting) = mpsc::channel();
    let worker = thread::spawn(move || {
        ready.send(()).unwrap();
        let result = EngineClient::from(settings).wait_ready(None, &preparation);
        drop(engine);
        drop(start);
        result
    });
    waiting.recv_timeout(Duration::from_secs(2)).unwrap();
    EngineShutdown::try_from(&client.settings).unwrap();
    let result = worker.join().unwrap();
    fallback.join().unwrap();
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Interrupted);
}

#[test]
fn cancelled_application_start_does_not_prepare_files_or_spawn_a_helper() {
    let temp = TempDir::new("vm").unwrap();
    let settings = Settings::from((temp.path().join("engine"), temp.path()));
    let owner = Owner::from(temp.path().join("profile"));
    owner.cancelled.store(true, Ordering::Release);
    let error = Status::try_from((
        &settings,
        temp.path().join("missing-helper").as_path(),
        &owner,
    ))
    .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::Interrupted);
    assert!(!temp.path().join("engine").exists());
}

#[test]
fn an_owner_created_before_its_profile_matches_after_a_symlinked_profile_is_created() {
    let temp = TempDir::new("vm").unwrap();
    let alias = temp.path().join("alias");
    let real = temp.path().join("real");
    fs::create_dir(&real).unwrap();
    unix_fs::symlink(&real, &alias).unwrap();
    let before = Owner::from(alias.join("profile"));
    fs::create_dir(real.join("profile")).unwrap();
    let after = Owner::from(real.join("profile"));
    assert_eq!(before.scope, after.scope);
}

#[test]
fn application_exit_does_not_stop_cli_or_another_profile_engine() {
    for existing in [None, Some("another-profile")] {
        let temp = TempDir::new("vm").unwrap();
        let mut settings = Settings::from((temp.path().join("engine"), temp.path()));
        SettingsIo::try_from(&mut settings).unwrap();
        let client = EngineClient::from(settings.clone());
        let _lease = client.lock().unwrap();
        let listener = UnixListener::bind(SettingsPaths::from(&settings).control_socket).unwrap();
        listener.set_nonblocking(true).unwrap();
        let state = State {
            phase: Phase::Ready,
            failure: None,
            owner: existing.map(|name| temp.path().join(name)),
        };
        fs::write(
            settings.directory.join("engine-state.json"),
            serde_json::to_vec(&state).unwrap(),
        )
        .unwrap();
        let owner = Owner::from(temp.path().join("current-profile"));
        OwnedShutdown::try_from((&client.settings, &owner)).unwrap();
        assert!(
            matches!(listener.accept(), Err(error) if error.kind() == io::ErrorKind::WouldBlock)
        );
        assert!(Status::from(&client.settings).running);
    }
}

#[test]
fn application_exit_stops_only_its_owned_engine_and_waits_for_machine_retirement() {
    for supervisor_running in [false, true] {
        let temp = TempDir::new("vm").unwrap();
        let mut settings = Settings::from((temp.path().join("engine"), temp.path()));
        SettingsIo::try_from(&mut settings).unwrap();
        let client = EngineClient::from(settings.clone());
        let lease = client.lock().unwrap();
        let lease = if supervisor_running {
            Some(lease)
        } else {
            drop(lease);
            None
        };
        let machine = client.lock_named("machine.lock").unwrap();
        let owner = Owner::from(temp.path().join("profile"));
        let state = State {
            phase: Phase::Ready,
            failure: None,
            owner: Some(owner.scope.clone()),
        };
        fs::write(
            settings.directory.join("engine-state.json"),
            serde_json::to_vec(&state).unwrap(),
        )
        .unwrap();
        let listener = UnixListener::bind(SettingsPaths::from(&settings).control_socket).unwrap();
        let (acknowledged, received) = mpsc::channel();
        let (retire, retired) = mpsc::channel();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 5];
            stream.read_exact(&mut request).unwrap();
            assert_eq!(&request, b"STOP\n");
            stream.write_all(b"STOPPING\n").unwrap();
            drop(lease);
            acknowledged.send(()).unwrap();
            retired.recv_timeout(Duration::from_secs(2)).unwrap();
            drop(machine);
        });
        let (done, finished) = mpsc::channel();
        let worker = thread::spawn(move || {
            done.send(OwnedShutdown::try_from((&client.settings, &owner)).map(|_| ()))
                .unwrap()
        });
        received.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(matches!(finished.try_recv(), Err(TryRecvError::Empty)));
        retire.send(()).unwrap();
        finished
            .recv_timeout(Duration::from_secs(2))
            .unwrap()
            .unwrap();
        server.join().unwrap();
        worker.join().unwrap();
    }
}

#[test]
fn orphaned_machine_lease_protects_guest_files_after_the_engine_exits() {
    let temp = TempDir::new("vm").unwrap();
    let mut settings = Settings::from((temp.path().join("engine"), temp.path()));
    SettingsIo::try_from(&mut settings).unwrap();
    fs::create_dir(SettingsPaths::from(&settings).rootfs).unwrap();
    let marker = SettingsPaths::from(&settings).rootfs.join("untouched");
    fs::write(&marker, b"orphan still running").unwrap();
    let engine = EngineClient::from(settings);
    let _orphan = engine.lock_named("machine.lock").unwrap();
    assert_eq!(
        EngineStartup::try_from((&engine.settings, None))
            .err()
            .unwrap()
            .kind(),
        io::ErrorKind::WouldBlock
    );
    assert_eq!(fs::read(marker).unwrap(), b"orphan still running");
}

#[test]
fn configuring_a_running_engine_preserves_its_saved_resources() {
    let temp = TempDir::new("vm").unwrap();
    let mut settings = Settings::from((temp.path().join("engine"), temp.path()));
    SettingsIo::try_from(&mut settings).unwrap();
    let path = SettingsIo::try_from(&settings).unwrap().0;
    let previous = fs::read(&path).unwrap();
    let mut engine = EngineClient::from(settings);
    let _running = engine.lock().unwrap();
    engine.settings.cpus = 4;
    assert_eq!(
        EngineStartup::try_from(&engine.settings)
            .err()
            .unwrap()
            .kind(),
        io::ErrorKind::WouldBlock
    );
    assert_eq!(fs::read(path).unwrap(), previous);
}

#[test]
fn preparing_a_running_vm_does_not_change_its_guest_files() {
    let temp = TempDir::new("vm").unwrap();
    let mut settings = Settings::from((temp.path().join("engine"), temp.path()));
    SettingsIo::try_from(&mut settings).unwrap();
    fs::create_dir(SettingsPaths::from(&settings).rootfs).unwrap();
    let marker = SettingsPaths::from(&settings).rootfs.join("untouched");
    fs::write(&marker, b"running").unwrap();
    let engine = EngineClient::from(settings);
    let _running = engine.lock().unwrap();

    let error = EngineStartup::try_from((&engine.settings, None))
        .err()
        .unwrap();
    assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
    assert_eq!(fs::read(marker).unwrap(), b"running");
    assert!(!temp.path().join("engine/data.raw").exists());
}
