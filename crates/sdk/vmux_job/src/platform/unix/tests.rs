use std::io;
use std::os::fd::AsRawFd;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::{BoundedProcess, Descriptors, OwnedProcessGroup, ProcessGroup};
use crate::handle::{BoundedProcessOptions, ProcessError, Reaper};

#[test]
fn captures_stdout_stderr_and_stdin() {
    let mut command = Command::new("/bin/sh");
    command.args(["-c", "cat; echo err-msg >&2"]);
    let options = BoundedProcessOptions::new(Duration::from_secs(5), 4096)
        .with_stdin(b"hello-stdin".to_vec());
    let output = BoundedProcess::run(command, options, || false).unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, b"hello-stdin");
    assert_eq!(output.stderr, b"err-msg\n");

    let mut quick = Command::new("/bin/sh");
    quick.args(["-c", "printf 'bounded-ok'"]);
    let quick_out = BoundedProcess::run_output(quick, Duration::from_secs(5), 1024).unwrap();
    assert!(quick_out.status.success());
    assert_eq!(quick_out.stdout, b"bounded-ok");
}

#[test]
fn enforces_output_limit_and_timeout_and_cancellation() {
    let mut big = Command::new("/bin/sh");
    big.args(["-c", "head -c 2048 /dev/zero"]);
    let error = BoundedProcess::run(
        big,
        BoundedProcessOptions::new(Duration::from_secs(5), 512),
        || false,
    )
    .unwrap_err();
    assert!(matches!(error, ProcessError::OutputLimitExceeded(512)));

    let mut slow = Command::new("/bin/sleep");
    slow.arg("10");
    let error = BoundedProcess::run(
        slow,
        BoundedProcessOptions::new(Duration::from_millis(80), 512)
            .with_grace(Duration::from_millis(20)),
        || false,
    )
    .unwrap_err();
    assert!(matches!(error, ProcessError::TimedOut));

    let canceled = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&canceled);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(40));
        flag.store(true, Ordering::Release);
    });
    let mut wait = Command::new("/bin/sleep");
    wait.arg("10");
    let error = BoundedProcess::run(
        wait,
        BoundedProcessOptions::new(Duration::from_secs(5), 512)
            .with_grace(Duration::from_millis(20)),
        || canceled.load(Ordering::Acquire),
    )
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
    let options = BoundedProcessOptions::new(Duration::from_secs(5), 4096);
    let output = BoundedProcess::run(command, options, || false).unwrap();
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
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn max_timeout_and_zero_drain_timeout_do_not_panic_or_skip_post_exit_drain() {
    let mut max_cmd = Command::new("/bin/sh");
    max_cmd.args(["-c", "printf 'ok'"]);
    let max_out = BoundedProcess::run(
        max_cmd,
        BoundedProcessOptions::new(Duration::MAX, 4096).with_drain_timeout(Duration::MAX),
        || false,
    )
    .unwrap();
    assert_eq!(max_out.stdout, b"ok");

    let mut zero_drain = Command::new("/bin/sh");
    zero_drain.args(["-c", "printf 'done'"]);
    let zero_out = BoundedProcess::run(
        zero_drain,
        BoundedProcessOptions::new(Duration::from_secs(5), 4096).with_drain_timeout(Duration::ZERO),
        || false,
    )
    .unwrap();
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
    Descriptors::isolate(&mut child).unwrap();
    assert!(!child.status().unwrap().success());
}

#[test]
fn exited_child_is_reaped_instead_of_remaining_a_zombie() {
    let child = Command::new("/bin/sh")
        .args(["-c", "exit 0"])
        .spawn()
        .unwrap();
    let pid = child.id() as libc::pid_t;
    Reaper::start(child).unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while ProcessGroup::alive(pid) {
        assert!(Instant::now() < deadline, "child was not reaped");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!ProcessGroup::alive(pid));
}

#[test]
fn isolated_spawn_still_reports_an_executable_that_does_not_exist() {
    let directory = tempfile::tempdir().unwrap();
    let mut command = Command::new(directory.path().join("missing"));
    Descriptors::isolate(&mut command).unwrap();
    assert_eq!(command.spawn().unwrap_err().kind(), io::ErrorKind::NotFound);
}

#[test]
fn process_group_rejects_pid_zero_and_one() {
    assert!(ProcessGroup::of(0).is_err());
    assert!(ProcessGroup::of(1).is_err());
    assert!(!ProcessGroup::alive(0));
    assert!(!ProcessGroup::alive(-1));
    assert!(ProcessGroup::alive(std::process::id() as i32));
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
    let group = OwnedProcessGroup::new(&mut command, Duration::from_millis(20)).unwrap();
    let leader = group.child.child.as_ref().unwrap().id() as i32;
    let deadline = Instant::now() + Duration::from_secs(2);
    while !child_pid_file.exists() {
        assert!(Instant::now() < deadline, "grandchild pid not written");
        std::thread::sleep(Duration::from_millis(5));
    }
    let descendant = std::fs::read_to_string(&child_pid_file)
        .unwrap()
        .trim()
        .parse::<i32>()
        .unwrap();
    assert!(ProcessGroup::alive(leader));
    assert!(ProcessGroup::alive(descendant));

    drop(group);

    let reap_deadline = Instant::now() + Duration::from_secs(2);
    while ProcessGroup::alive(leader) || ProcessGroup::alive(descendant) {
        assert!(Instant::now() < reap_deadline, "group survived drop");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn terminate_then_kill_handles_duration_max_grace_without_overflow() {
    let mut command = Command::new("/bin/sleep");
    command.arg("10");
    let mut group = OwnedProcessGroup::spawn(&mut command).unwrap();
    let child = group.child.child.as_mut().unwrap();
    let status = ProcessGroup::terminate_then_kill(child, Duration::MAX).unwrap();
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
    let options = BoundedProcessOptions::new(Duration::from_millis(200), 4096)
        .with_grace(Duration::ZERO)
        .with_kill_group_on_exit(false);

    let result = BoundedProcess::run(command, options, || false);
    assert!(matches!(result, Err(ProcessError::TimedOut)));

    let descendant = std::fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse::<i32>()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while ProcessGroup::alive(descendant) {
        assert!(Instant::now() < deadline, "descendant survived timeout");
        std::thread::sleep(Duration::from_millis(10));
    }
}
