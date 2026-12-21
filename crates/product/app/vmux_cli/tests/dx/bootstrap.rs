use super::*;
#[cfg(not(feature = "runtime"))]
use assert_cmd::assert::OutputAssertExt;
use predicates::prelude::*;

#[test]
#[cfg(unix)]
fn cleanup_preview_reports_the_preserved_cache_usage() {
    let fixture = Fixture::new();
    std::fs::create_dir_all(fixture.target.join("debug/.fingerprint")).unwrap();
    std::fs::write(
        fixture.target.join("debug/.fingerprint/current"),
        "warm cache",
    )
    .unwrap();
    std::fs::write(
        fixture.target.join("CACHEDIR.TAG"),
        "Signature: 8a477f597d28d172789f06886806bc55",
    )
    .unwrap();
    fixture.script(
        "du",
        "#!/bin/sh\nshift\nfor path do printf '1048576\\t%s\\n' \"$path\"; done\n",
    );
    let before = fixture
        .command()
        .args(["cache", "status"])
        .output()
        .unwrap();
    assert!(before.status.success());
    let before = String::from_utf8(before.stdout).unwrap();
    let summary = before
        .lines()
        .find(|line| line.contains("GiB of compile caches"))
        .unwrap();
    let (_, usage) = summary.split_once(", ").unwrap();
    fixture
        .command()
        .env_remove("VMUX_BUILD_STORAGE_APPLY")
        .args(["cache", "clean"])
        .assert()
        .success()
        .stdout(predicate::str::contains(usage));
    assert_eq!(
        std::fs::read_to_string(fixture.target.join("debug/.fingerprint/current")).unwrap(),
        "warm cache"
    );
}

#[test]
#[cfg(unix)]
fn unsafe_cargo_target_is_refused_before_seed_or_tool_execution() {
    let fixture = Fixture::new();
    let target = fixture.directory.path().join("target-link");
    std::os::unix::fs::symlink(&fixture.target, &target).unwrap();
    fixture
        .command()
        .env("CARGO_TARGET_DIR", &target)
        .args(["internal", "cargo", "--", "build"])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "dedicated, nonsymlink Cargo target directory",
        ));
    assert!(!fixture.root.join("build.log").exists());
    assert!(!fixture.root.join(".vmux-seed").exists());
    assert!(fixture.root.join("Cargo.toml").is_file());
}

#[test]
#[cfg(unix)]
fn bootstrap_releases_its_lock_and_preserves_original_environment_and_arguments() {
    let fixture = Fixture::new();
    fixture.bootstrap();
    std::fs::write(
        fixture.root.join(".env"),
        "BOOTSTRAP_ORIGINAL=from-dotenv\n",
    )
    .unwrap();
    fixture
        .command()
        .env_remove("VMUX_DX_HANDOFF")
        .env("BOOTSTRAP_ROOT", &fixture.root)
        .env("BOOTSTRAP_ORIGINAL", "from-os")
        .env(
            "VMUX_TARGET_LOCK_ROOT",
            fixture.directory.path().join("bootstrap-locks"),
        )
        .args(["doctor", "--root", fixture.root.to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicate::str::contains(format!(
            "1\nfrom-os\ndoctor\n--root\n{}\n",
            fixture.root.display()
        )));
    assert!(fixture.root.join("bootstrap-compiled").is_file());
}

#[test]
#[cfg(unix)]
fn bootstrap_refuses_fifo_compiler_inputs_without_waiting_for_a_writer() {
    let fixture = Fixture::new();
    fixture.bootstrap();
    let lock = fixture.root.join("Cargo.lock");
    std::fs::remove_file(&lock).unwrap();
    let path = std::ffi::CString::new(lock.as_os_str().as_encoded_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
    fixture
        .command()
        .env_remove("VMUX_DX_HANDOFF")
        .args(["doctor", "--root", fixture.root.to_str().unwrap()])
        .timeout(std::time::Duration::from_secs(10))
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "CLI compiler input must be a regular file",
        ));
    assert!(!fixture.root.join("bootstrap-compiled").exists());
}

#[test]
#[cfg(unix)]
fn bootstrap_rechecks_capacity_under_its_lock_before_compilation() {
    let fixture = Fixture::new();
    fixture.bootstrap();
    fixture.script("df", r#"#!/bin/sh
if [ -e "$BOOTSTRAP_ROOT/capacity-checked" ]; then free=0; else
    touch "$BOOTSTRAP_ROOT/capacity-checked"; free=1000000000
fi
printf 'Filesystem 1024-blocks Used Available Capacity Mounted on\nfixture 1000000000 0 %s 0%% /\n' "$free"
"#);
    fixture
        .command()
        .env_remove("VMUX_DX_HANDOFF")
        .env("BOOTSTRAP_ROOT", &fixture.root)
        .env("VMUX_BUILD_STORAGE_MIN_GIB", "1")
        .env("VMUX_BUILD_STORAGE_WARN_GIB", "1")
        .env(
            "VMUX_TARGET_LOCK_ROOT",
            fixture.directory.path().join("bootstrap-locks"),
        )
        .args(["doctor", "--root", fixture.root.to_str().unwrap()])
        .assert()
        .failure()
        .stderr(predicate::str::contains("Insufficient build space"));
    assert!(!fixture.root.join("bootstrap-compiled").exists());
}

#[test]
#[cfg(all(unix, not(feature = "runtime")))]
fn bootstrap_compile_cancellation_drains_before_releasing_the_lock() {
    let fixture = Fixture::new();
    fixture.bootstrap();
    fixture.script(
        "cargo",
        r#"#!/bin/sh
trap '' INT TERM
printf '%s' "$$" > "$BOOTSTRAP_ROOT/bootstrap-started.pending"
mv "$BOOTSTRAP_ROOT/bootstrap-started.pending" "$BOOTSTRAP_ROOT/bootstrap-started"
sleep 60
"#,
    );
    let mut command = fixture.native(env!("CARGO_BIN_EXE_vmux"));
    command
        .env_remove("VMUX_DX_HANDOFF")
        .env("BOOTSTRAP_ROOT", &fixture.root)
        .env(
            "VMUX_TARGET_LOCK_ROOT",
            fixture.directory.path().join("bootstrap-locks"),
        )
        .args(["doctor", "--root", fixture.root.to_str().unwrap()]);
    let mut child = WorkspaceChild(command.spawn().unwrap());
    let marker = fixture.root.join("bootstrap-started");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !marker.exists() {
        assert!(
            child.0.try_wait().unwrap().is_none(),
            "bootstrap exited before compile"
        );
        assert!(
            std::time::Instant::now() < deadline,
            "bootstrap compile did not start"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let pid: i32 = std::fs::read_to_string(marker).unwrap().parse().unwrap();
    unsafe {
        libc::kill(child.0.id() as i32, libc::SIGINT);
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    let status = loop {
        if let Some(status) = child.0.try_wait().unwrap() {
            break status;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "bootstrap did not drain"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    assert_eq!(status.code(), Some(130));
    assert_eq!(unsafe { libc::kill(pid, 0) }, -1);
    assert!(!fixture.root.join("bootstrap-compiled").exists());
}

#[test]
#[cfg(all(unix, not(feature = "runtime")))]
fn git_configuration_failures_do_not_count_as_missing_core_worktree() {
    let fixture = Fixture::new();
    fixture
        .command()
        .args(["cache", "-b", "main", "status"])
        .assert()
        .success();
    fixture.script(
        "git",
        r#"#!/bin/sh
case "$*" in
  'config --local --get core.worktree') exit 73 ;;
  *) exec /usr/bin/git "$@" ;;
esac
"#,
    );
    fixture
        .command()
        .args(["cache", "-b", "main", "status"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("Git repository read failed"))
        .stderr(predicate::str::contains("73"));
}

#[test]
#[cfg(all(unix, not(feature = "runtime")))]
fn resolved_launch_cancellation_drains_a_tool_that_ignores_the_signal() {
    let fixture = Fixture::new();
    let drain_script = r#"#!/bin/sh
trap '' TERM INT
printf '%s' $$ > "$TEST_ROOT/tool-started"
sleep 60 &
printf '%s' "$!" > "$TEST_ROOT/tool-child.pending"
mv "$TEST_ROOT/tool-child.pending" "$TEST_ROOT/tool-child"
wait
"#;
    if cfg!(target_os = "macos") {
        let app = fixture
            .target
            .join("release/Vmux (9999999).app/Contents/MacOS");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(app.join("vmux_desktop"), "fixture").unwrap();
        fixture.script("codesign", drain_script);
    } else {
        let release = fixture.target.join("release");
        std::fs::create_dir_all(&release).unwrap();
        let binary = release.join("vmux_desktop");
        std::fs::write(&binary, drain_script).unwrap();
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut child = WorkspaceChild(
        std::process::Command::new(env!("CARGO_BIN_EXE_vmux"))
            .current_dir(&fixture.root)
            .args(["run", "-p", "local"])
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", fixture.root.join("bin").display()),
            )
            .env("CARGO_TARGET_DIR", &fixture.target)
            .env_remove("CARGO_BUILD_TARGET")
            .env("TEST_ROOT", &fixture.root)
            .env("TEST_OPEN_LOG", fixture.root.join("open.log"))
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap(),
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !fixture.root.join("tool-child").exists() {
        assert!(
            std::time::Instant::now() < deadline,
            "signature verification never started"
        );
        assert!(child.0.try_wait().unwrap().is_none());
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let pid: i32 = std::fs::read_to_string(fixture.root.join("tool-started"))
        .unwrap()
        .parse()
        .unwrap();
    let _cleanup = OwnedGroup(pid);
    let descendant: i32 = std::fs::read_to_string(fixture.root.join("tool-child"))
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(unsafe { libc::kill(child.0.id() as i32, libc::SIGTERM) }, 0);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    loop {
        if let Some(status) = child.0.try_wait().unwrap() {
            assert_eq!(status.code(), Some(143));
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "CLI did not finish cancellation"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    while unsafe { libc::kill(descendant, 0) } == 0 {
        assert!(
            std::time::Instant::now() < deadline,
            "owned tool survived CLI exit"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(!fixture.root.join("open.log").exists());
}

#[test]
#[cfg(all(unix, not(feature = "runtime")))]
fn workspace_capacity_is_rechecked_before_compilation() {
    let fixture = WorkspaceFixture::new();
    fixture.tool("df", r#"
if [ -e "$VMUX_WORKSPACE_TEST_ROOT/capacity-first" ]; then free=0; else
    touch "$VMUX_WORKSPACE_TEST_ROOT/capacity-first"
    free=2097152
fi
printf 'Filesystem 1024-blocks Used Available Capacity Mounted on\nfixture 2097152 0 %s 0%% /\n' "$free"
"#);
    fixture
        .run(&["fixtures", "echo"])
        .env("VMUX_BUILD_STORAGE_MIN_GIB", "1")
        .env("VMUX_BUILD_STORAGE_WARN_GIB", "1")
        .assert()
        .failure()
        .stderr(predicate::str::contains("Insufficient build space"));
    assert!(!fixture.root.join("compiled").exists());
}

#[test]
#[cfg(all(unix, not(feature = "runtime")))]
fn workspace_capacity_probe_cancels_and_drains_before_exit() {
    let fixture = WorkspaceFixture::new();
    fixture.tool(
        "df",
        r#"
trap '' TERM INT
printf '%s' $$ > "$VMUX_WORKSPACE_TEST_ROOT/probe.pending"
mv "$VMUX_WORKSPACE_TEST_ROOT/probe.pending" "$VMUX_WORKSPACE_TEST_ROOT/probe-started"
exec sleep 60
"#,
    );
    let mut command = fixture.command();
    command
        .args(["fixtures", "echo"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let mut child = WorkspaceChild(command.spawn().unwrap());
    let marker = fixture.root.join("probe-started");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !marker.exists() {
        assert!(
            std::time::Instant::now() < deadline,
            "capacity probe never started"
        );
        assert!(child.0.try_wait().unwrap().is_none());
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let pid: i32 = std::fs::read_to_string(marker).unwrap().parse().unwrap();
    assert_eq!(unsafe { libc::kill(child.0.id() as i32, libc::SIGINT) }, 0);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    loop {
        if let Some(status) = child.0.try_wait().unwrap() {
            assert_eq!(status.code(), Some(130));
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "capacity probe did not drain"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_ne!(unsafe { libc::kill(pid, 0) }, 0);
    assert!(!fixture.root.join("compiled").exists());
}

#[test]
#[cfg(all(target_os = "macos", not(feature = "runtime")))]
fn debug_fifo_inputs_are_refused_before_launching() {
    for name in [".vmux-dev-ready", "vmux"] {
        let fixture = Fixture::new();
        fixture.command().args(["build"]).assert().success();
        let path = fixture.target.join("debug").join(name);
        std::fs::remove_file(&path).unwrap();
        let path = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
        fixture
            .command()
            .args(["run"])
            .timeout(std::time::Duration::from_secs(10))
            .assert()
            .failure()
            .stderr(predicate::str::contains(
                "Debug input must be a regular file",
            ));
        assert!(!fixture.root.join("open.log").exists());
    }
}

#[test]
#[cfg(all(unix, not(feature = "runtime")))]
fn repository_read_cancellation_preserves_the_signal_and_prevents_following_stages() {
    let fixture = Fixture::new();
    fixture.script(
        "git",
        r#"#!/bin/sh
case "$*" in
  'worktree list --porcelain -z')
    printf '%s' $$ > "$TEST_ROOT/git-started"
    sleep 60 &
    printf '%s' "$!" > "$TEST_ROOT/git-descendant.pending"
    mv "$TEST_ROOT/git-descendant.pending" "$TEST_ROOT/git-descendant"
    wait
    ;;
  *)
    printf '%s\n' "$*" >> "$TEST_ROOT/git-following"
    exec /usr/bin/git "$@"
    ;;
esac
"#,
    );
    let mut child = WorkspaceChild(
        std::process::Command::new(env!("CARGO_BIN_EXE_vmux"))
            .current_dir(&fixture.root)
            .args(["cache", "-b", "main", "status"])
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", fixture.root.join("bin").display()),
            )
            .env("CARGO_TARGET_DIR", &fixture.target)
            .env("TEST_ROOT", &fixture.root)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap(),
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !fixture.root.join("git-descendant").exists() {
        assert!(
            std::time::Instant::now() < deadline,
            "Git read never started"
        );
        assert!(
            child.0.try_wait().unwrap().is_none(),
            "CLI exited before its Git read"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let descendant: i32 = std::fs::read_to_string(fixture.root.join("git-descendant"))
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(unsafe { libc::kill(child.0.id() as i32, libc::SIGTERM) }, 0);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    loop {
        if let Some(status) = child.0.try_wait().unwrap() {
            assert_eq!(status.code(), Some(143));
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "CLI did not process cancellation"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    while unsafe { libc::kill(descendant, 0) } == 0 {
        assert!(
            std::time::Instant::now() < deadline,
            "Git descendant survived cancellation"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let following = fixture.root.join("git-following");
    if following.exists() {
        let commands = std::fs::read_to_string(following).unwrap();
        assert!(!commands.contains("--git-common-dir"));
        assert!(!commands.contains("core.worktree"));
    }
}

#[test]
#[cfg(target_os = "macos")]
fn signing_identity_provisioning_verifies_creation_and_stops_after_import_failure() {
    for fail in [false, true] {
        let fixture = Fixture::new();
        fixture.script(
            "openssl",
            r#"#!/bin/sh
next=
for arg do
  if [ -n "$next" ]; then printf fixture > "$arg"; next=; continue; fi
  case "$arg" in -out|-keyout) next=yes;; esac
done
"#,
        );
        fixture.script("security", r#"#!/bin/sh
case "$1" in
  find-identity) if [ -f "$TEST_ROOT/created" ]; then printf '1) fixture "Fixture Identity"\n'; fi ;;
  import) [ "${FAIL_IMPORT:-0}" != 1 ] || exit 45; test -f "$2" || exit 46; touch "$TEST_ROOT/created" ;;
  add-trusted-cert) test -f "$TEST_ROOT/created" || exit 47; touch "$TEST_ROOT/trusted" ;;
esac
"#);
        let mut command = fixture.command();
        command
            .args(["internal", "ensure-signing"])
            .env_remove("APPLE_SIGNING_IDENTITY")
            .env("VMUX_LOCAL_SIGNING_IDENTITY", "Fixture Identity")
            .env(
                "VMUX_LOCAL_CODESIGN_KEYCHAIN",
                fixture.root.join("fixture.keychain-db"),
            )
            .env("TEST_ROOT", &fixture.root)
            .env("FAIL_IMPORT", if fail { "1" } else { "0" });
        if fail {
            command.assert().code(45);
            assert!(!fixture.root.join("trusted").exists());
        } else {
            command
                .assert()
                .success()
                .stdout(predicate::str::contains("Fixture Identity"));
            assert!(fixture.root.join("created").is_file());
            assert!(fixture.root.join("trusted").is_file());
        }
    }
}
