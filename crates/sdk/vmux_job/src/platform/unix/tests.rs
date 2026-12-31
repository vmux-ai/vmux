use std::fs;
use std::io;
use std::os::fd::AsRawFd;
use std::process::{self, Command, ExitStatus};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use super::{BoundedProcess, Descriptors, OwnedProcessGroup, ProcessAlive, ProcessGroup};
use crate::handle::{BoundedProcessOptions, ProcessError, Reaper};

#[test]
fn captures_stdout_stderr_and_stdin() {
    let mut command = Command::new("/bin/sh");
    command.args(["-c", "cat; echo err-msg >&2"]);
    let options = BoundedProcessOptions {
        stdin: Some(b"hello-stdin".to_vec()),
        ..BoundedProcessOptions::from((Duration::from_secs(5), 4096))
    };
    let output = BoundedProcess::try_from((command, options, || false))
        .unwrap()
        .0;
    assert!(output.status.success());
    assert_eq!(output.stdout, b"hello-stdin");
    assert_eq!(output.stderr, b"err-msg\n");

    let mut quick = Command::new("/bin/sh");
    quick.args(["-c", "printf 'bounded-ok'"]);
    let quick_out = BoundedProcess::try_from((quick, Duration::from_secs(5), 1024))
        .unwrap()
        .0;
    assert!(quick_out.status.success());
    assert_eq!(quick_out.stdout, b"bounded-ok");
}

#[test]
fn enforces_output_limit_and_timeout_and_cancellation() {
    let mut big = Command::new("/bin/sh");
    big.args(["-c", "head -c 2048 /dev/zero"]);
    let error = BoundedProcess::try_from((
        big,
        BoundedProcessOptions::from((Duration::from_secs(5), 512)),
        || false,
    ))
    .unwrap_err();
    assert!(matches!(error, ProcessError::OutputLimitExceeded(512)));

    let mut slow = Command::new("/bin/sleep");
    slow.arg("10");
    let error = BoundedProcess::try_from((
        slow,
        BoundedProcessOptions {
            grace: Duration::from_millis(20),
            ..BoundedProcessOptions::from((Duration::from_millis(80), 512))
        },
        || false,
    ))
    .unwrap_err();
    assert!(matches!(error, ProcessError::TimedOut));

    let canceled = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&canceled);
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(40));
        flag.store(true, Ordering::Release);
    });
    let mut wait = Command::new("/bin/sleep");
    wait.arg("10");
    let error = BoundedProcess::try_from((
        wait,
        BoundedProcessOptions {
            grace: Duration::from_millis(20),
            ..BoundedProcessOptions::from((Duration::from_secs(5), 512))
        },
        || canceled.load(Ordering::Acquire),
    ))
    .unwrap_err();
    assert!(matches!(error, ProcessError::Canceled));
}

#[test]
fn kills_background_grandchild_even_when_pipes_drain_immediately() {
    let mut command = Command::new("/bin/sh");
    command.args([
        "-c",
        "sleep 30 >/dev/null 2>&1 & printf '%s' \"$!\"; exit 0",
    ]);
    let options = BoundedProcessOptions::from((Duration::from_secs(5), 4096));
    let output = BoundedProcess::try_from((command, options, || false))
        .unwrap()
        .0;
    assert!(output.status.success());
    let pid: i32 = String::from_utf8(output.stdout)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while unsafe { libc::kill(pid, 0) } == 0 {
        assert!(
            Instant::now() < deadline,
            "background grandchild {pid} leaked after exit"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn max_timeout_and_zero_drain_timeout_do_not_panic_or_skip_post_exit_drain() {
    let mut max_cmd = Command::new("/bin/sh");
    max_cmd.args(["-c", "printf 'ok'"]);
    let max_out = BoundedProcess::try_from((
        max_cmd,
        BoundedProcessOptions {
            drain_timeout: Duration::MAX,
            ..BoundedProcessOptions::from((Duration::MAX, 4096))
        },
        || false,
    ))
    .unwrap()
    .0;
    assert_eq!(max_out.stdout, b"ok");

    let mut zero_drain = Command::new("/bin/sh");
    zero_drain.args(["-c", "printf 'done'"]);
    let zero_out = BoundedProcess::try_from((
        zero_drain,
        BoundedProcessOptions {
            drain_timeout: Duration::ZERO,
            ..BoundedProcessOptions::from((Duration::from_secs(5), 4096))
        },
        || false,
    ))
    .unwrap()
    .0;
    assert_eq!(zero_out.stdout, b"done");
}

#[test]
fn isolated_child_cannot_access_a_parent_descriptor_that_would_otherwise_be_inherited() {
    let file = tempfile::tempfile().unwrap();
    let descriptor = file.as_raw_fd();
    let flags = unsafe { libc::fcntl(descriptor, libc::F_GETFD) };
    assert!(flags >= 0);
    assert_eq!(
        unsafe { libc::fcntl(descriptor, libc::F_SETFD, flags & !libc::FD_CLOEXEC) },
        0
    );
    let path = format!("/dev/fd/{descriptor}");
    assert!(
        Command::new("/bin/test")
            .args(["-e", &path])
            .status()
            .unwrap()
            .success()
    );
    let mut child = Command::new("/bin/test");
    child.args(["-e", &path]);
    Descriptors::try_from(&mut child).unwrap();
    assert!(!child.status().unwrap().success());
}

#[test]
fn exited_child_is_reaped_instead_of_remaining_a_zombie() {
    let child = Command::new("/bin/sh")
        .args(["-c", "exit 0"])
        .spawn()
        .unwrap();
    let pid = child.id() as libc::pid_t;
    <()>::try_from(Reaper(child)).unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while ProcessAlive::from(pid).0 {
        assert!(Instant::now() < deadline, "child was not reaped");
        thread::sleep(Duration::from_millis(5));
    }
    assert!(!ProcessAlive::from(pid).0);
}

#[test]
fn isolated_spawn_still_reports_an_executable_that_does_not_exist() {
    let directory = tempfile::tempdir().unwrap();
    let mut command = Command::new(directory.path().join("missing"));
    Descriptors::try_from(&mut command).unwrap();
    assert_eq!(command.spawn().unwrap_err().kind(), io::ErrorKind::NotFound);
}

#[test]
fn process_group_rejects_pid_zero_and_one() {
    assert!(ProcessGroup::try_from(0).is_err());
    assert!(ProcessGroup::try_from(1).is_err());
    assert!(!ProcessAlive::from(0).0);
    assert!(!ProcessAlive::from(-1).0);
    assert!(ProcessAlive::from(process::id() as i32).0);
}

#[test]
fn owned_process_group_drop_terminates_and_reaps_descendants() {
    let directory = tempfile::tempdir().unwrap();
    let child_pid_file = directory.path().join("child.pid");
    let mut command = Command::new("/bin/sh");
    command.args([
        "-c",
        "sleep 60 & echo $! > \"$1\"; wait",
        "spawn-test",
        child_pid_file.to_str().unwrap(),
    ]);
    let group = OwnedProcessGroup::try_from((&mut command, Duration::from_millis(20))).unwrap();
    let leader = group.child.child.as_ref().unwrap().id() as i32;
    let deadline = Instant::now() + Duration::from_secs(2);
    while !child_pid_file.exists() {
        assert!(Instant::now() < deadline, "grandchild pid not written");
        thread::sleep(Duration::from_millis(5));
    }
    let descendant = fs::read_to_string(&child_pid_file)
        .unwrap()
        .trim()
        .parse::<i32>()
        .unwrap();
    assert!(ProcessAlive::from(leader).0);
    assert!(ProcessAlive::from(descendant).0);

    drop(group);

    let reap_deadline = Instant::now() + Duration::from_secs(2);
    while ProcessAlive::from(leader).0 || ProcessAlive::from(descendant).0 {
        assert!(Instant::now() < reap_deadline, "group survived drop");
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn terminate_then_kill_handles_duration_max_grace_without_overflow() {
    let mut command = Command::new("/bin/sleep");
    command.arg("10");
    let mut group = OwnedProcessGroup::try_from((&mut command, Duration::MAX)).unwrap();
    let status = ExitStatus::try_from(&mut group.child).unwrap();
    assert!(!status.success());
}

#[test]
fn timeout_kills_surviving_descendant_after_leader_reaped_without_kill_group_on_exit() {
    let dir = tempfile::tempdir().unwrap();
    let pid_file = dir.path().join("descendant.pid");
    let mut command = Command::new("/bin/sh");
    command.args([
        "-c",
        "sleep 60 & echo $! > \"$1\"; exit 0",
        "timeout-descendant",
        pid_file.to_str().unwrap(),
    ]);
    let options = BoundedProcessOptions {
        grace: Duration::ZERO,
        kill_group_on_exit: false,
        ..BoundedProcessOptions::from((Duration::from_millis(200), 4096))
    };

    let result = BoundedProcess::try_from((command, options, || false));
    assert!(matches!(result, Err(ProcessError::TimedOut)));

    let descendant = fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse::<i32>()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while ProcessAlive::from(descendant).0 {
        assert!(Instant::now() < deadline, "descendant survived timeout");
        thread::sleep(Duration::from_millis(10));
    }
}
