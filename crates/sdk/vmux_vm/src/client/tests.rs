use std::io::{self, Read, Write};
use std::process::Command;
use std::time::{Duration, Instant};

use super::*;
use crate::engine::{Phase, State};
use crate::{Settings, SettingsIo, SettingsPaths};

#[test]
fn stopping_before_the_first_start_is_idempotent() {
    let directory = tempfile::tempdir().unwrap();
    let settings = Settings::new(directory.path().join("uninitialized"), directory.path());
    let client = EngineClient::new(settings);
    client.stop().unwrap();
    client.stop().unwrap();
}

#[test]
fn stopping_owned_before_the_first_start_is_idempotent() {
    let directory = tempfile::tempdir().unwrap();
    let engine_dir = directory.path().join("uninitialized");
    let settings = Settings::new(engine_dir.clone(), directory.path());
    let owner = Owner::new(directory.path().join("profile"));
    let client = EngineClient::new(settings);
    client.stop_owned(&owner).unwrap();
    client.stop_owned(&owner).unwrap();
    assert!(!engine_dir.exists());
}

#[test]
fn waiting_for_an_existing_supervisor_returns_when_it_has_stopped() {
    let directory = tempfile::tempdir().unwrap();
    let mut settings = Settings::new(directory.path().join("engine"), directory.path());
    SettingsIo::validate(&mut settings).unwrap();
    let owner = Owner::new(directory.path().join("profile"));
    let interrupt = owner.clone();
    let worker = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        interrupt.cancel();
    });
    let error = EngineClient::new(settings)
        .wait_ready(None, &Preparation::new(Some(&owner)))
        .unwrap_err();
    assert_ne!(error.kind(), io::ErrorKind::Interrupted);
    assert!(error.to_string().contains("stopped during startup"));
    worker.join().unwrap();
}

#[test]
fn cancelling_one_operation_preserves_its_profile_and_quit_cancels_later_operations() {
    let directory = tempfile::tempdir().unwrap();
    let profile = Owner::new(directory.path().join("profile"));
    let first = profile.operation();
    first.cancel();
    assert_eq!(
        first.check().unwrap_err().kind(),
        io::ErrorKind::Interrupted
    );
    profile.check().unwrap();
    let second = profile.operation();
    second.check().unwrap();
    profile.cancel();
    assert_eq!(
        second.check().unwrap_err().kind(),
        io::ErrorKind::Interrupted
    );
}

#[test]
fn split_shutdown_acknowledgements_are_read_as_one_frame() {
    let directory = tempfile::tempdir().unwrap();
    let mut settings = Settings::new(directory.path().join("engine"), directory.path());
    SettingsIo::validate(&mut settings).unwrap();
    let listener =
        std::os::unix::net::UnixListener::bind(SettingsPaths::from(&settings).control_socket)
            .unwrap();
    let worker = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0; 5];
        stream.read_exact(&mut request).unwrap();
        assert_eq!(&request, b"STOP\n");
        stream.write_all(b"STOP").unwrap();
        std::thread::sleep(Duration::from_millis(10));
        stream.write_all(b"PING\n").unwrap();
    });
    EngineClient::new(settings).request_stop().unwrap();
    worker.join().unwrap();
}

#[test]
fn cancelling_preparation_kills_and_reaps_an_in_progress_child() {
    let temp = tempfile::tempdir().unwrap();
    let pid_path = temp.path().join("child.pid");
    let owner = Owner::new(temp.path().join("profile"));
    let running = owner.clone();
    let path = pid_path.clone();
    let worker = std::thread::spawn(move || {
        let mut command = Command::new("/bin/sh");
        command
            .args(["-c", "printf '%s' $$ > \"$1\"; sleep 30 & wait", "sh"])
            .arg(path);
        Preparation::new(Some(&running)).run(&mut command)
    });
    let deadline = Instant::now() + Duration::from_secs(2);
    let pid: libc::pid_t = loop {
        if let Ok(value) = std::fs::read_to_string(&pid_path)
            && let Ok(pid) = value.parse()
        {
            break pid;
        }
        assert!(Instant::now() < deadline, "preparation child did not start");
        std::thread::sleep(Duration::from_millis(10));
    };
    owner.cancel();
    assert_eq!(
        worker.join().unwrap().unwrap_err().kind(),
        io::ErrorKind::Interrupted
    );
    assert_eq!(unsafe { libc::kill(pid, 0) }, -1);
    assert_eq!(io::Error::last_os_error().raw_os_error(), Some(libc::ESRCH));
}

#[test]
fn independent_stop_cancels_preparation_before_waiting_for_the_start_lease() {
    let temp = tempfile::tempdir().unwrap();
    let mut settings = Settings::new(temp.path().join("engine"), temp.path());
    SettingsIo::validate(&mut settings).unwrap();
    let client = EngineClient::new(settings.clone());
    let start = client.lock_named("start.lock").unwrap();
    let engine = client.lock().unwrap();
    std::fs::write(
        settings.directory.join("engine-state.json"),
        serde_json::to_vec(&State {
            phase: Phase::Ready,
            failure: None,
            owner: None,
        })
        .unwrap(),
    )
    .unwrap();
    let preparation = Preparation::new(None).watch(&settings.directory).unwrap();
    let pid_path = temp.path().join("child.pid");
    let path = pid_path.clone();
    let worker = std::thread::spawn(move || {
        let mut command = Command::new("/bin/sh");
        command
            .args(["-c", "printf '%s' $$ > \"$1\"; exec sleep 30", "sh"])
            .arg(path);
        let result = preparation.run(&mut command);
        drop(engine);
        drop(start);
        result
    });
    let deadline = Instant::now() + Duration::from_secs(2);
    let pid: libc::pid_t = loop {
        if let Ok(value) = std::fs::read_to_string(&pid_path)
            && let Ok(pid) = value.parse()
        {
            break pid;
        }
        assert!(Instant::now() < deadline, "preparation child did not start");
        std::thread::sleep(Duration::from_millis(10));
    };
    client.stop().unwrap();
    assert!(
        Instant::now() < deadline,
        "Stop waited for preparation instead of cancelling it"
    );
    assert_eq!(
        worker.join().unwrap().unwrap_err().kind(),
        io::ErrorKind::Interrupted
    );
    assert_eq!(unsafe { libc::kill(pid, 0) }, -1);
    let retry = Preparation::new(None).watch(&settings.directory).unwrap();
    retry.check().unwrap();
    client.stop().unwrap();
    assert_eq!(
        retry.check().unwrap_err().kind(),
        io::ErrorKind::Interrupted
    );
}

#[test]
fn independent_stop_cancels_readiness_before_the_control_socket_is_published() {
    let directory = tempfile::tempdir().unwrap();
    let mut settings = Settings::new(directory.path().join("engine"), directory.path());
    SettingsIo::validate(&mut settings).unwrap();
    let client = EngineClient::new(settings.clone());
    let start = client.lock_named("start.lock").unwrap();
    let engine = client.lock().unwrap();
    let preparation = Preparation::new(None).watch(&settings.directory).unwrap();
    let state_path = settings.directory.join("engine-state.json");
    let fallback = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(1));
        std::fs::write(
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
    let (ready, waiting) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        ready.send(()).unwrap();
        let result = EngineClient::new(settings).wait_ready(None, &preparation);
        drop(engine);
        drop(start);
        result
    });
    waiting.recv_timeout(Duration::from_secs(2)).unwrap();
    client.stop().unwrap();
    let result = worker.join().unwrap();
    fallback.join().unwrap();
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Interrupted);
}

#[test]
fn cancelled_application_start_does_not_prepare_files_or_spawn_a_helper() {
    let temp = tempfile::tempdir().unwrap();
    let settings = Settings::new(temp.path().join("engine"), temp.path());
    let owner = Owner::new(temp.path().join("profile"));
    owner.cancel();
    let error = EngineClient::new(settings)
        .start_owned(&temp.path().join("missing-helper"), &owner)
        .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::Interrupted);
    assert!(!temp.path().join("engine").exists());
}

#[test]
fn an_owner_created_before_its_profile_matches_after_a_symlinked_profile_is_created() {
    let temp = tempfile::tempdir().unwrap();
    let alias = temp.path().join("alias");
    let real = temp.path().join("real");
    std::fs::create_dir(&real).unwrap();
    std::os::unix::fs::symlink(&real, &alias).unwrap();
    let before = Owner::new(alias.join("profile"));
    std::fs::create_dir(real.join("profile")).unwrap();
    let after = Owner::new(real.join("profile"));
    assert_eq!(before.scope, after.scope);
}

#[test]
fn application_exit_does_not_stop_cli_or_another_profile_engine() {
    for existing in [None, Some("another-profile")] {
        let temp = tempfile::tempdir().unwrap();
        let mut settings = Settings::new(temp.path().join("engine"), temp.path());
        SettingsIo::validate(&mut settings).unwrap();
        let client = EngineClient::new(settings.clone());
        let _lease = client.lock().unwrap();
        let listener =
            std::os::unix::net::UnixListener::bind(SettingsPaths::from(&settings).control_socket)
                .unwrap();
        listener.set_nonblocking(true).unwrap();
        let state = State {
            phase: Phase::Ready,
            failure: None,
            owner: existing.map(|name| temp.path().join(name)),
        };
        std::fs::write(
            settings.directory.join("engine-state.json"),
            serde_json::to_vec(&state).unwrap(),
        )
        .unwrap();
        client
            .stop_owned(&Owner::new(temp.path().join("current-profile")))
            .unwrap();
        assert!(
            matches!(listener.accept(), Err(error) if error.kind() == io::ErrorKind::WouldBlock)
        );
        assert!(client.status().running);
    }
}

#[test]
fn application_exit_stops_only_its_owned_engine_and_waits_for_machine_retirement() {
    for supervisor_running in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let mut settings = Settings::new(temp.path().join("engine"), temp.path());
        SettingsIo::validate(&mut settings).unwrap();
        let client = EngineClient::new(settings.clone());
        let lease = client.lock().unwrap();
        let lease = if supervisor_running {
            Some(lease)
        } else {
            drop(lease);
            None
        };
        let machine = client.lock_named("machine.lock").unwrap();
        let owner = Owner::new(temp.path().join("profile"));
        let state = State {
            phase: Phase::Ready,
            failure: None,
            owner: Some(owner.scope.clone()),
        };
        std::fs::write(
            settings.directory.join("engine-state.json"),
            serde_json::to_vec(&state).unwrap(),
        )
        .unwrap();
        let listener =
            std::os::unix::net::UnixListener::bind(SettingsPaths::from(&settings).control_socket)
                .unwrap();
        let (acknowledged, received) = std::sync::mpsc::channel();
        let (retire, retired) = std::sync::mpsc::channel();
        let server = std::thread::spawn(move || {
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
        let (done, finished) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || done.send(client.stop_owned(&owner)).unwrap());
        received.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(matches!(
            finished.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Empty)
        ));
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
    let temp = tempfile::tempdir().unwrap();
    let mut settings = Settings::new(temp.path().join("engine"), temp.path());
    SettingsIo::validate(&mut settings).unwrap();
    std::fs::create_dir(SettingsPaths::from(&settings).rootfs).unwrap();
    let marker = SettingsPaths::from(&settings).rootfs.join("untouched");
    std::fs::write(&marker, b"orphan still running").unwrap();
    let engine = EngineClient::new(settings);
    let _orphan = engine.lock_named("machine.lock").unwrap();
    assert_eq!(
        engine.prepare().unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    assert_eq!(std::fs::read(marker).unwrap(), b"orphan still running");
}

#[test]
fn configuring_a_running_engine_preserves_its_saved_resources() {
    let temp = tempfile::tempdir().unwrap();
    let mut settings = Settings::new(temp.path().join("engine"), temp.path());
    SettingsIo::validate(&mut settings).unwrap();
    let path = SettingsIo::save(&settings).unwrap();
    let previous = std::fs::read(&path).unwrap();
    let mut engine = EngineClient::new(settings);
    let _running = engine.lock().unwrap();
    engine.settings.cpus = 4;
    assert_eq!(
        engine.configure().unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    assert_eq!(std::fs::read(path).unwrap(), previous);
}

#[test]
fn preparing_a_running_vm_does_not_change_its_guest_files() {
    let temp = tempfile::tempdir().unwrap();
    let mut settings = Settings::new(temp.path().join("engine"), temp.path());
    SettingsIo::validate(&mut settings).unwrap();
    std::fs::create_dir(SettingsPaths::from(&settings).rootfs).unwrap();
    let marker = SettingsPaths::from(&settings).rootfs.join("untouched");
    std::fs::write(&marker, b"running").unwrap();
    let engine = EngineClient::new(settings);
    let _running = engine.lock().unwrap();

    let error = engine.prepare().unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
    assert_eq!(std::fs::read(marker).unwrap(), b"running");
    assert!(!temp.path().join("engine/data.raw").exists());
}
