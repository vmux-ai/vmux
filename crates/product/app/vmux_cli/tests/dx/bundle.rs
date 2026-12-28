#[cfg(unix)]
use std::fs;
#[cfg(target_os = "macos")]
use std::io::Read;
#[cfg(target_os = "macos")]
use std::os::unix::fs as unix_fs;
#[cfg(all(target_os = "macos", not(feature = "runtime")))]
use std::path::PathBuf;
#[cfg(unix)]
use std::process;
#[cfg(target_os = "macos")]
use std::str::from_utf8;
#[cfg(target_os = "macos")]
use std::time::{Duration, SystemTime};

#[cfg(unix)]
use predicates::str as predicate_str;

use super::*;

#[test]
#[cfg(target_os = "macos")]
fn debug_bundle_preserves_metadata_and_reuses_signatures_until_inputs_change() {
    let fixture = Fixture::new();
    let debug = fixture.target.join("debug");
    fs::create_dir_all(&debug).unwrap();
    for name in ["vmux", "vmux_vm", "vmux_service", "vmux_desktop"] {
        fs::write(debug.join(name), format!("#!/bin/sh\nprintf '{name}'\n")).unwrap();
        fs::set_permissions(debug.join(name), fs::Permissions::from_mode(0o755)).unwrap();
    }
    fixture.script(
        "plist-buddy",
        "#!/bin/sh\nexec /usr/libexec/PlistBuddy \"$@\"\n",
    );
    fixture.script("rustc", "#!/bin/sh\nprintf '%s\\n' \"$TEST_STDLIB\"\n");
    fixture.script(
        "codesign",
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$TEST_SIGN_LOG\"\n",
    );
    let stdlib = fixture.directory.path().join("stdlib with spaces");
    fs::create_dir_all(&stdlib).unwrap();
    let log = fixture.root.join("signatures.log");
    for _ in 0..2 {
        fixture
            .command()
            .args(["internal", "debug-bundle"])
            .env("TEST_STDLIB", &stdlib)
            .env("TEST_SIGN_LOG", &log)
            .assert()
            .success();
    }
    let app = debug.join("Vmux Dev.app");
    let plist = plist::Value::from_file(app.join("Contents/Info.plist")).unwrap();
    let dictionary = plist.as_dictionary().unwrap();
    assert_eq!(
        dictionary["CFBundleIdentifier"].as_string(),
        Some("ai.vmux.desktop.dev")
    );
    assert_eq!(
        dictionary["CFBundleDisplayName"].as_string(),
        Some("Vmux Dev (main)")
    );
    let service = app.join("Contents/Library/LoginItems/Vmux Service.app");
    let plist = plist::Value::from_file(service.join("Contents/Info.plist")).unwrap();
    let dictionary = plist.as_dictionary().unwrap();
    assert_eq!(
        dictionary["CFBundleExecutable"].as_string(),
        Some("Vmux Service")
    );
    assert_eq!(dictionary["LSUIElement"].as_boolean(), Some(true));
    assert_eq!(
        fs::read(app.join("Contents/MacOS/vmux_desktop")).unwrap(),
        fs::read(debug.join("vmux_desktop")).unwrap()
    );
    let first = fs::read_to_string(&log).unwrap();
    assert_eq!(
        first
            .lines()
            .filter(|line| line.starts_with("--force"))
            .count(),
        2
    );
    fs::write(debug.join("vmux_desktop"), "#!/bin/sh\nprintf 'rebuilt'\n").unwrap();
    fixture
        .command()
        .args(["internal", "debug-bundle"])
        .env("TEST_STDLIB", &stdlib)
        .env("TEST_SIGN_LOG", &log)
        .assert()
        .success();
    let after = fs::read_to_string(&log).unwrap();
    assert_eq!(
        after
            .lines()
            .filter(|line| line.starts_with("--force"))
            .count(),
        3
    );
    assert_eq!(
        fs::read(app.join("Contents/MacOS/vmux_desktop")).unwrap(),
        fs::read(debug.join("vmux_desktop")).unwrap()
    );
}

#[test]
#[cfg(target_os = "macos")]
fn native_launch_refusal_keeps_the_tool_diagnostic_and_exit_status() {
    let fixture = Fixture::new();
    let app = fixture
        .target
        .join("release/Vmux (9999999).app/Contents/MacOS");
    fs::create_dir_all(&app).unwrap();
    fs::write(app.join("vmux_desktop"), "fixture").unwrap();
    fixture.script(
        "codesign",
        "#!/bin/sh\nprintf 'fixture signature permission denied\\n' >&2\nexit 44\n",
    );
    fixture
        .command()
        .args(["run", "-p", "local"])
        .assert()
        .code(44)
        .stderr(predicate_str::contains(
            "fixture signature permission denied",
        ));
    assert!(!fixture.root.join("open.log").exists());
}

#[test]
#[cfg(target_os = "macos")]
fn local_run_opens_the_newest_completed_product_bundle_and_forwards_test_environment() {
    let fixture = Fixture::new();
    let release = fixture.target.join("release");
    fs::create_dir_all(&release).unwrap();
    for (name, timestamp) in [
        ("Vmux (9999999).app", 1),
        ("Vmux (newer).app", 2),
        ("Vmux.app", 3),
        ("Other (newest).app", 4),
    ] {
        let app = release.join(name);
        fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        fs::write(app.join("Contents/MacOS/vmux_desktop"), "fixture").unwrap();
        fs::File::open(&app)
            .unwrap()
            .set_times(
                fs::FileTimes::new()
                    .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(timestamp)),
            )
            .unwrap();
    }
    unix_fs::symlink(release.join("Vmux.app"), release.join("Vmux (symlink).app")).unwrap();
    fixture.script(
        "open",
        "#!/bin/sh\nprintf '%s\\0' \"$@\" > \"$TEST_OPEN_LOG\"\n",
    );
    let data = fixture.directory.path().join("copied store");
    fs::write(fixture.root.join(".env"), "VMUX_PROFILE=from-file\nVMUX_DATA_DIR=/file-data-must-not-win\nVMUX_REMOTE_RELAY_URL=https://production.invalid:443\n").unwrap();
    for command in ["run", "desktop"] {
        let open_log = fixture.root.join("open.log");
        if open_log.exists() {
            fs::remove_file(&open_log).unwrap();
        }
        fixture
            .command()
            .args([command, "main", "-p", "local"])
            .env("VMUX_PROFILE", "work")
            .env_remove("VMUX_TEST")
            .env("VMUX_DATA_DIR", &data)
            .env("VMUX_TEST_ENV_KEYS", "1")
            .env("VMUX_REMOTE_RELAY_URL", "https://localhost:8787")
            .assert()
            .success();
        let output = fs::read(fixture.root.join("open.log")).unwrap();
        let actual = output
            .split(|byte| *byte == 0)
            .filter(|value| !value.is_empty())
            .map(|value| from_utf8(value).unwrap().to_owned())
            .collect::<Vec<_>>();
        assert_eq!(
            actual,
            vec![
                "--env".to_owned(),
                "VMUX_PROFILE=work".into(),
                "--env".into(),
                format!("VMUX_DATA_DIR={}", data.display()),
                "--env".into(),
                "VMUX_TEST_ENV_KEYS=1".into(),
                "--env".into(),
                "VMUX_REMOTE_RELAY_URL=https://localhost:8787".into(),
                release
                    .join("Vmux (9999999).app")
                    .canonicalize()
                    .unwrap()
                    .display()
                    .to_string(),
            ]
        );
        assert!(!fixture.root.join("build.log").exists());
    }
}

#[test]
#[cfg(all(target_os = "macos", not(feature = "runtime")))]
fn onboarding_launch_isolates_each_attempt_and_preserves_normal_launch_settings() {
    let fixture = Fixture::new();
    fixture.command().args(["build"]).assert().success();
    fixture.script(
        "open",
        "#!/bin/sh\nprintf '%s\\0' \"$@\" > \"$TEST_OPEN_LOG\"\n",
    );
    let persistent = fixture.directory.path().join("persistent");
    fs::create_dir_all(&persistent).unwrap();
    fs::write(persistent.join("existing"), "keep").unwrap();
    let mut created = Vec::new();
    for command in ["run", "desktop"] {
        fixture
            .command()
            .args([command, "main"])
            .env("VMUX_ONBOARDING_FRESH", "1")
            .env("VMUX_PROFILE", "work")
            .env("VMUX_DATA_DIR", &persistent)
            .env("VMUX_TEST_ENV_KEYS", "1")
            .assert()
            .success();
        let output = fs::read(fixture.root.join("open.log")).unwrap();
        let arguments: Vec<_> = output
            .split(|byte| *byte == 0)
            .filter(|value| !value.is_empty())
            .map(|value| from_utf8(value).unwrap())
            .collect();
        assert!(arguments.contains(&"VMUX_PROFILE=fresh"));
        assert!(arguments.contains(&"VMUX_TEST_ENV_KEYS=0"));
        let data = arguments
            .iter()
            .find_map(|value| value.strip_prefix("VMUX_DATA_DIR="))
            .unwrap();
        let data = PathBuf::from(data);
        assert!(data.join("profiles/fresh/home").is_dir());
        assert!(data.join("config/projects").is_dir());
        assert!(!data.join("existing").exists());
        assert!(!created.contains(&data));
        created.push(data);
    }
    fixture
        .command()
        .args(["desktop", "main"])
        .env_remove("VMUX_ONBOARDING_FRESH")
        .env("VMUX_PROFILE", "work")
        .env("VMUX_DATA_DIR", &persistent)
        .env("VMUX_TEST_ENV_KEYS", "1")
        .assert()
        .success();
    let output = fs::read(fixture.root.join("open.log")).unwrap();
    let arguments: Vec<_> = output
        .split(|byte| *byte == 0)
        .filter(|value| !value.is_empty())
        .map(|value| from_utf8(value).unwrap())
        .collect();
    assert!(arguments.contains(&"VMUX_PROFILE=work"));
    assert!(arguments.contains(&"VMUX_TEST_ENV_KEYS=1"));
    assert!(arguments.contains(&format!("VMUX_DATA_DIR={}", persistent.display()).as_str()));
    assert_eq!(
        fs::read_to_string(persistent.join("existing")).unwrap(),
        "keep"
    );
    for directory in created {
        fs::remove_dir_all(directory).unwrap();
    }
}

#[test]
#[cfg(target_os = "macos")]
fn packaged_artifacts_are_verified_before_publication_and_failed_builds_preserve_existing_outputs()
{
    let fixture = Fixture::new();
    let app = fixture.target.join("release/Vmux (9999999).app");
    fs::create_dir_all(&app).unwrap();
    fs::write(app.join("sentinel"), "previous artifact").unwrap();
    for failure in ["FAIL_PACKAGE", "FAIL_SIGNATURE"] {
        fixture
            .command()
            .args(["build", "-p", "local"])
            .env(failure, "1")
            .assert()
            .failure();
        assert_eq!(
            fs::read_to_string(app.join("sentinel")).unwrap(),
            "previous artifact"
        );
    }
    fixture
        .command()
        .args(["build", "-p", "local"])
        .assert()
        .success();
    assert!(!app.join("sentinel").exists());
    assert!(app.join("Contents/MacOS/vmux_vm").is_file());
    let signing = fs::read_to_string(fixture.root.join("signing.log")).unwrap();
    assert!(
        signing
            .lines()
            .any(|line| line.contains("hypervisor.entitlements")
                && line.ends_with("Contents/MacOS/vmux_vm"))
    );
    assert!(
        app.join("Contents/Library/LoginItems/Vmux Service.app/Contents/MacOS/Vmux Service")
            .is_file()
    );
    let build_log = fs::read(fixture.root.join("build.log")).unwrap();
    fixture
        .command()
        .args(["run", "-p", "local"])
        .assert()
        .success();
    assert_eq!(fs::read(fixture.root.join("build.log")).unwrap(), build_log);
}

#[test]
#[cfg(target_os = "macos")]
fn desktop_and_run_auto_build_missing_artifacts_and_reuse_existing_ones() {
    for (command, profile, expected_suffix) in [
        ("desktop", "local", "release/Vmux (9999999).app"),
        ("run", "local", "release/Vmux (9999999).app"),
        ("desktop", "dev", "debug/Vmux Dev.app"),
        ("run", "dev", "debug/Vmux Dev.app"),
        ("desktop", "release", "release/Vmux.app"),
    ] {
        let fixture = Fixture::new();
        let mut first = fixture.command();
        first.args([command, "main", "-p", profile]);
        if profile == "release" {
            first
                .env("VMUX_CI_FAST_PACKAGE", "1")
                .env("GITHUB_EVENT_NAME", "pull_request")
                .env("GITHUB_REF", "refs/pull/1/merge")
                .env("IS_RELEASE_PR", "0");
        }
        first.assert().success();
        let build_log = fs::read(fixture.root.join("build.log")).unwrap();
        assert!(
            !build_log.is_empty(),
            "{command} -p {profile} did not build"
        );
        let opened = fs::read_to_string(fixture.root.join("open.log")).unwrap();
        assert!(
            opened.trim().ends_with(expected_suffix),
            "{command} -p {profile} opened unexpected target: {opened}"
        );

        fs::remove_file(fixture.root.join("open.log")).unwrap();
        let mut second = fixture.command();
        second.args([command, "main", "-p", profile]);
        if profile == "release" {
            second
                .env("VMUX_CI_FAST_PACKAGE", "1")
                .env("GITHUB_EVENT_NAME", "pull_request")
                .env("GITHUB_REF", "refs/pull/1/merge")
                .env("IS_RELEASE_PR", "0");
        }
        second.assert().success();
        assert_eq!(
            fs::read(fixture.root.join("build.log")).unwrap(),
            build_log,
            "{command} -p {profile} rebuilt an existing artifact"
        );
        let reopened = fs::read_to_string(fixture.root.join("open.log")).unwrap();
        assert!(
            reopened.trim().ends_with(expected_suffix),
            "{command} -p {profile} reopened unexpected target: {reopened}"
        );
    }
}

#[test]
#[cfg(target_os = "macos")]
fn desktop_launch_refuses_silently_focusing_a_different_running_bundle_of_the_same_profile() {
    let fixture = Fixture::new();
    fixture.command().args(["build", "main"]).assert().success();
    let other_app = "/tmp/other-worktree/target/debug/Vmux Dev.app";
    fixture.script(
        "ps",
        &format!("#!/bin/sh\nprintf '4242 {other_app}/Contents/MacOS/vmux_desktop\\n'\n"),
    );
    let output = fixture
        .command()
        .args(["desktop", "main"])
        .assert()
        .failure();
    let stderr = String::from_utf8_lossy(&output.get_output().stderr);
    assert!(
        stderr.contains(other_app) && stderr.contains("4242"),
        "expected conflicting running app details in stderr, got: {stderr}"
    );
    assert!(!fixture.root.join("open.log").exists());
}

#[test]
#[cfg(unix)]
fn cache_clean_summarizes_removed_deps_files_instead_of_logging_each_file() {
    let fixture = Fixture::new();
    let deps = fixture.target.join("debug/deps");
    fs::create_dir_all(&deps).unwrap();
    fs::write(
        fixture.target.join("CACHEDIR.TAG"),
        "Signature: 8a477f597d28d172789f06886806bc55\n",
    )
    .unwrap();
    for index in 0..5 {
        fs::write(
            deps.join(format!("vmux_sample-{index:016x}.rcgu.o")),
            b"object",
        )
        .unwrap();
    }
    let output = fixture
        .command()
        .args(["cache", "clean", "--apply"])
        .assert()
        .success();
    let stdout = String::from_utf8_lossy(&output.get_output().stdout);
    assert!(
        stdout.contains("Build storage: removed 5 cached files from "),
        "expected single summary line for deps cleanup, got:\n{stdout}"
    );
    assert!(
        !stdout.contains(".rcgu.o"),
        "deps cleanup must not log individual .rcgu.o files:\n{stdout}"
    );
}

#[test]
#[cfg(unix)]
fn no_build_fails_fast_with_resolved_branch_and_profile_or_launches_existing_artifact() {
    let fixture = Fixture::new();
    for (command, branch_arg, profile) in [
        ("desktop", Some("main"), "local"),
        ("desktop", None, "local"),
        ("run", Some("main"), "dev"),
        ("desktop", None, "release"),
    ] {
        let mut args = vec![command];
        if let Some(branch) = branch_arg {
            args.push(branch);
        }
        args.extend(["-p", profile, "--no-build"]);
        fixture
            .command()
            .args(args)
            .assert()
            .failure()
            .stderr(predicate_str::contains("main"))
            .stderr(predicate_str::contains(profile));
        assert!(!fixture.root.join("build.log").exists());
        assert!(!fixture.root.join("open.log").exists());
    }

    let worktree = fixture.directory.path().join("alias-dir");
    for args in [
        vec!["add", "Cargo.toml", "vmux.toml", "packaging", "crates"],
        vec![
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            "Fixture",
        ],
        vec![
            "worktree",
            "add",
            "-b",
            "feature/launch-check",
            worktree.to_str().unwrap(),
        ],
    ] {
        let output = process::Command::new("/usr/bin/git")
            .arg("-C")
            .arg(&fixture.root)
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{:?}", output);
    }
    fixture
        .command()
        .args(["desktop", "alias-dir", "-p", "local", "--no-build"])
        .assert()
        .failure()
        .stderr(predicate_str::contains("feature/launch-check"))
        .stderr(predicate_str::contains("local"));
    assert!(!fixture.root.join("build.log").exists());
    assert!(!fixture.root.join("open.log").exists());

    fs::write(fixture.target.join("release"), "not a directory").unwrap();
    fixture
        .command()
        .args(["desktop", "main", "-p", "local"])
        .assert()
        .failure()
        .stderr(predicate_str::is_match("(?i)not a directory").unwrap());
    assert!(!fixture.root.join("build.log").exists());
    fs::remove_file(fixture.target.join("release")).unwrap();

    if cfg!(target_os = "macos") {
        fs::create_dir_all(fixture.target.join("release")).unwrap();
        fs::write(fixture.target.join("release/Vmux.app"), "not a directory").unwrap();
        fixture
            .command()
            .args(["desktop", "main", "-p", "release"])
            .assert()
            .failure()
            .stderr(predicate_str::contains("not a directory"));
        assert!(!fixture.root.join("build.log").exists());
        fs::remove_file(fixture.target.join("release/Vmux.app")).unwrap();

        let app = fixture
            .target
            .join("release/Vmux (9999999).app/Contents/MacOS");
        fs::create_dir_all(&app).unwrap();
        fs::write(app.join("vmux_desktop"), "fixture").unwrap();
    } else {
        #[cfg(unix)]
        {
            let release = fixture.target.join("release");
            fs::create_dir_all(&release).unwrap();
            let binary = release.join("vmux_desktop");
            fs::write(&binary, "#!/bin/sh\nprintf launched > \"$TEST_OPEN_LOG\"\n").unwrap();
            fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    fixture
        .command()
        .args(["desktop", "main", "-p", "local", "--no-build"])
        .assert()
        .success();
    assert!(!fixture.root.join("build.log").exists());
    assert!(fixture.root.join("open.log").is_file());

    fixture
        .command()
        .args(["run", "-P", "web", "--no-build"])
        .assert()
        .failure()
        .stderr(predicate_str::contains("--no-build"));
}

#[test]
#[cfg(target_os = "macos")]
fn stale_head_auto_rebuilds_local_and_dev_or_fails_fast_with_no_build() {
    for (profile, first_suffix, second_suffix) in [
        (
            "local",
            "release/Vmux (1111111).app",
            "release/Vmux (2222222).app",
        ),
        ("dev", "debug/Vmux Dev.app", "debug/Vmux Dev.app"),
    ] {
        let fixture = Fixture::new();
        let revision = fixture.root.join("head-rev");
        fs::write(&revision, "1111111\n").unwrap();
        fixture.script(
            "git",
            "#!/bin/sh\ncase \"$*\" in *'rev-parse --short=7 HEAD'*) cat \"$TEST_HEAD_REV\";; *) exec /usr/bin/git \"$@\";; esac\n",
        );
        fixture
            .command()
            .args(["desktop", "main", "-p", profile])
            .env("TEST_HEAD_REV", &revision)
            .assert()
            .success();
        let first_build = fs::read(fixture.root.join("build.log")).unwrap();
        assert!(!first_build.is_empty());
        let first_open = fs::read_to_string(fixture.root.join("open.log")).unwrap();
        assert!(first_open.trim().ends_with(first_suffix), "{first_open}");

        fs::write(&revision, "2222222\n").unwrap();
        fs::remove_file(fixture.root.join("open.log")).unwrap();
        fixture
            .command()
            .args(["desktop", "main", "-p", profile, "--no-build"])
            .env("TEST_HEAD_REV", &revision)
            .assert()
            .failure()
            .stderr(predicate_str::contains("main"))
            .stderr(predicate_str::contains("2222222"))
            .stderr(predicate_str::contains(profile));
        assert_eq!(
            fs::read(fixture.root.join("build.log")).unwrap(),
            first_build
        );
        assert!(!fixture.root.join("open.log").exists());

        fixture
            .command()
            .args(["desktop", "main", "-p", profile])
            .env("TEST_HEAD_REV", &revision)
            .assert()
            .success();
        let second_build = fs::read(fixture.root.join("build.log")).unwrap();
        assert!(second_build.len() > first_build.len());
        let second_open = fs::read_to_string(fixture.root.join("open.log")).unwrap();
        assert!(second_open.trim().ends_with(second_suffix), "{second_open}");

        fs::remove_file(fixture.root.join("open.log")).unwrap();
        fixture
            .command()
            .args(["desktop", "main", "-p", profile])
            .env("TEST_HEAD_REV", &revision)
            .assert()
            .success();
        assert_eq!(
            fs::read(fixture.root.join("build.log")).unwrap(),
            second_build
        );
        assert!(fixture.root.join("open.log").is_file());

        if profile == "dev" {
            fs::write(&revision, "3333333\n").unwrap();
            fs::write(fixture.target.join("debug/vmux_desktop"), "tampered").unwrap();
            fs::remove_file(fixture.root.join("open.log")).unwrap();
            fixture
                .command()
                .args(["desktop", "main", "-p", "dev"])
                .env("TEST_HEAD_REV", &revision)
                .assert()
                .failure()
                .stderr(predicate_str::contains("incomplete or has changed"));
            assert_eq!(
                fs::read(fixture.root.join("build.log")).unwrap(),
                second_build
            );
            assert!(!fixture.root.join("open.log").exists());
        }
    }
}

#[test]
#[cfg(target_os = "macos")]
fn auto_build_failure_preserves_exit_code_and_skips_launch() {
    for (profile, env_key, expected_code) in
        [("dev", "FAIL_BUILD", 42), ("local", "FAIL_PACKAGE", 43)]
    {
        let fixture = Fixture::new();
        fixture
            .command()
            .args(["desktop", "main", "-p", profile])
            .env(env_key, "1")
            .assert()
            .code(expected_code);
        assert!(!fixture.root.join("open.log").exists());
    }
}

#[test]
#[cfg(target_os = "macos")]
fn debug_vm_helpers_are_verified_and_rebundling_preserves_open_executables() {
    let fixture = Fixture::new();
    fixture.command().args(["build"]).assert().success();
    let debug = fixture.target.join("debug");
    let app = debug.join("Vmux Dev.app");
    for (source, relative) in [
        ("vmux_vm", "Contents/MacOS/vmux_vm"),
        (
            "vmux_service",
            "Contents/Library/LoginItems/Vmux Service.app/Contents/MacOS/Vmux Service",
        ),
        ("vmux_desktop", "Contents/MacOS/vmux_desktop"),
    ] {
        let bundled = app.join(relative);
        let previous = fs::read(&bundled).unwrap();
        let mut mapped = fs::File::open(&bundled).unwrap();
        let changed = format!("changed {source}\n");
        fs::write(debug.join(source), changed.as_bytes()).unwrap();
        fixture
            .command()
            .args(["internal", "debug-sign"])
            .assert()
            .success();
        fixture
            .command()
            .args(["internal", "debug-bundle"])
            .assert()
            .success();
        let mut retained = Vec::new();
        mapped.read_to_end(&mut retained).unwrap();
        assert_eq!(retained, previous);
        assert_eq!(fs::read(bundled).unwrap(), changed.as_bytes());
    }
    let missing = Fixture::new();
    missing.command().args(["build"]).assert().success();
    fs::remove_file(
        missing
            .target
            .join("debug/Vmux Dev.app/Contents/MacOS/vmux_vm"),
    )
    .unwrap();
    missing.command().args(["run"]).assert().failure();
    assert!(!missing.root.join("open.log").exists());
}

#[test]
#[cfg(target_os = "macos")]
fn signing_keychain_is_restored_even_when_certificate_import_fails() {
    let fixture = Fixture::new();
    fixture
        .command()
        .args(["build", "-p", "local"])
        .env("APPLE_CERTIFICATE", "QUJD")
        .env("APPLE_CERTIFICATE_PASSWORD", "fixture-password")
        .env("FAIL_IMPORT", "1")
        .assert()
        .code(45);
    let log = fs::read_to_string(fixture.root.join("security.log")).unwrap();
    assert!(log.contains("list-keychains -d user -s login.keychain-db system.keychain"));
    assert!(log.lines().last().unwrap().starts_with("delete-keychain "));
    assert!(!fixture.root.join("build.log").exists());
}

#[test]
#[cfg(target_os = "macos")]
fn package_callbacks_prepare_the_configured_cef_sdk_cache_for_cargo() {
    let fixture = Fixture::new();
    let log = fixture.root.join("cargo-environment");
    fixture
        .command()
        .args(["internal", "package-binaries"])
        .env("TEST_BUILD_ENV", &log)
        .env_remove("CEF_PATH")
        .assert()
        .success();
    let cache = fixture.directory.path().join("cef-sdk");
    assert_eq!(
        fs::read_to_string(log).unwrap(),
        cache.display().to_string()
    );
    assert!(cache.is_dir());
}

#[test]
#[cfg(target_os = "macos")]
fn package_callbacks_refuse_missing_bundle_paths_before_mutation() {
    let fixture = Fixture::new();
    let sentinel = fixture
        .root
        .join("Contents/Resources/webview-apps/sentinel");
    fs::create_dir_all(sentinel.parent().unwrap()).unwrap();
    fs::write(&sentinel, "keep").unwrap();
    for task in ["before-package", "finalize-package"] {
        fixture
            .command()
            .args(["internal", task])
            .env("CARGO_PACKAGER_FORMAT", "dmg")
            .env_remove("VMUX_APP_BUNDLE")
            .assert()
            .failure()
            .stderr(predicate_str::contains("Missing VMUX_APP_BUNDLE"));
        assert_eq!(fs::read_to_string(&sentinel).unwrap(), "keep");
    }
    fixture
        .command()
        .args(["internal", "verify-bundle"])
        .assert()
        .failure()
        .stderr(predicate_str::contains("Missing app bundle path"));
}
