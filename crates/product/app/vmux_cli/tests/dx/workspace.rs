use super::*;
#[cfg(not(feature = "runtime"))]
use assert_cmd::assert::OutputAssertExt;
use predicates::prelude::*;

#[cfg(unix)]
#[test]
fn cargo_children_receive_command_specific_incremental_defaults_and_overrides() {
    let fixture = Fixture::new();
    fixture.script("cargo", "#!/bin/sh\ncase \"$1\" in -V|--version) printf 'cargo 1.95.0\\n';; *) printf '%s' \"${CARGO_INCREMENTAL:-unset}\" > \"$TEST_INCREMENTAL_LOG\";; esac\n");
    let log = fixture.root.join("incremental.log");
    for (command, ci, override_value, expected) in [
        ("build", false, None, "1"),
        ("test", false, None, "0"),
        ("check", false, None, "0"),
        ("clippy", false, None, "0"),
        ("build", true, None, "0"),
        ("build", false, Some("0"), "0"),
        ("test", false, Some("1"), "1"),
    ] {
        let mut invocation = fixture.command();
        invocation
            .env("TEST_INCREMENTAL_LOG", &log)
            .env("VMUX_BUILD_PROFILE", "dev")
            .env_remove("CARGO_INCREMENTAL")
            .env_remove("CI")
            .args(["internal", "cargo", "--", command]);
        if ci {
            invocation.env("CI", "true");
        }
        if let Some(value) = override_value {
            invocation.env("CARGO_INCREMENTAL", value);
        }
        invocation.assert().success();
        assert_eq!(std::fs::read_to_string(&log).unwrap(), expected);
    }
}

#[test]
#[cfg(not(feature = "runtime"))]
fn provider_forwarding_uses_positional_indexes_and_places_the_delimiter_last() {
    let fixture = WorkspaceFixture::new();
    std::fs::write(
        fixture.root.join("provider.ron"),
        r#"(cli:Some((commands:[(
        id:"fixture",name:"fixtures",commands:[(
            id:"fixture.echo",name:"echo",arguments:[
                (id:"second",index:Some(2)),
                (id:"forward",index:Some(3),trailing:true),
                (id:"option",long:Some("option")),
                (id:"first",index:Some(1)),
            ],
        )],subcommand_required:true,
    )])))"#,
    )
    .unwrap();
    fixture.run(&["fixtures", "echo", "first value", "second value", "--option", "option value", "--", "--literal", "tail value"])
        .assert().success()
        .stdout("fixtures\necho\n--option\noption value\nfirst value\nsecond value\n--\n--literal\ntail value\n");
}

#[test]
#[cfg(all(unix, not(feature = "runtime")))]
fn provider_help_refuses_a_fifo_manifest_without_waiting_for_a_writer() {
    let fixture = WorkspaceFixture::new();
    let path = fixture.root.join("provider.ron");
    std::fs::remove_file(&path).unwrap();
    let output = std::process::Command::new("mkfifo")
        .arg(&path)
        .output()
        .unwrap();
    assert!(output.status.success());
    fixture
        .run(&["fixtures", "--help"])
        .timeout(std::time::Duration::from_secs(2))
        .assert()
        .failure()
        .stderr(predicate::str::contains("Workspace provider manifest"));
    assert!(!fixture.root.join("compiled").exists());
}

#[test]
#[cfg(not(feature = "runtime"))]
fn workspace_help_uses_the_declared_manifest_without_building_the_provider() {
    let fixture = WorkspaceFixture::new();
    fixture
        .run(&["fixtures", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("echo"));
    assert!(!fixture.root.join("compiled").exists());
}

#[test]
#[cfg(not(feature = "runtime"))]
fn workspace_arguments_keep_spaces_and_forwarded_tool_options_without_shell_evaluation() {
    let fixture = WorkspaceFixture::new();
    let literal = "$(touch unexpected)";
    fixture
        .run(&[
            "fixtures",
            "--root",
            fixture.root.to_str().unwrap(),
            "echo",
            "--",
            "two words",
            literal,
            "--option",
            "--root",
            "/forwarded-path-must-not-select-a-provider",
        ])
        .assert()
        .success()
        .stdout(format!(
            "fixtures\n--root\n{}\necho\n--\ntwo words\n{literal}\n--option\n--root\n/forwarded-path-must-not-select-a-provider\n",
            fixture.root.display()
        ));
    assert!(!fixture.root.join("unexpected").exists());
}

#[test]
#[cfg(not(feature = "runtime"))]
fn workspace_compile_failure_preserves_its_status_and_prevents_invocation() {
    let fixture = WorkspaceFixture::new();
    fixture.tool("cargo", "exit 23\n");
    fixture
        .run(&["fixtures", "echo"])
        .assert()
        .code(23)
        .stdout("");
    assert!(!fixture.root.join("compiled").exists());
}

#[test]
#[cfg(not(feature = "runtime"))]
fn workspace_provider_cannot_claim_the_builtin_dx_namespace() {
    let fixture = WorkspaceFixture::new();
    fixture.manifest("fixtures", "dx.external");
    fixture.run(&["fixtures", "echo"]).assert().failure();
    assert!(!fixture.root.join("compiled").exists());
}

#[test]
#[cfg(not(feature = "runtime"))]
fn running_workspace_provider_does_not_hold_its_compile_cache_lock() {
    let fixture = WorkspaceFixture::new();
    let mut command = fixture.command();
    command.args(["fixtures", "hold"]);
    let mut child = WorkspaceChild(command.spawn().unwrap());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !fixture.root.join("started").exists() {
        if std::time::Instant::now() > deadline {
            child.0.kill().unwrap();
            panic!("provider never started");
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    fixture
        .run(&["fixtures", "echo"])
        .timeout(std::time::Duration::from_secs(10))
        .assert()
        .success()
        .stdout("fixtures\necho\n");
    unsafe {
        libc::kill(child.0.id() as i32, libc::SIGINT);
    }
    let status = child.0.wait().unwrap();
    assert_eq!(status.code(), Some(130));
}

#[test]
#[cfg(not(feature = "runtime"))]
fn workspace_provider_interprets_its_own_dotenv_after_root_selection() {
    let fixture = WorkspaceFixture::new();
    std::fs::write(
        fixture.root.join(".env"),
        "VMUX_WORKSPACE_PRIVATE_VALUE=must-not-be-preloaded\n",
    )
    .unwrap();
    std::fs::write(
        fixture.root.join("provider-template"),
        "#!/bin/sh\nprintf '%s' \"${VMUX_WORKSPACE_PRIVATE_VALUE-absent}\"\n",
    )
    .unwrap();
    fixture
        .run(&["fixtures", "echo"])
        .env_remove("VMUX_WORKSPACE_PRIVATE_VALUE")
        .assert()
        .success()
        .stdout("absent");
}

#[test]
fn development_help_exposes_the_agreed_options_and_excludes_internal_integrations() {
    Command::cargo_bin("vmux")
        .unwrap()
        .args(["build", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("-p, --build-profile"))
        .stdout(predicate::str::contains("-P, --platform"))
        .stdout(predicate::str::contains("[BRANCH]"))
        .stdout(predicate::str::contains("-b, --branch").not());
    Command::cargo_bin("vmux")
        .unwrap()
        .args(["dx", "test", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("sdk"));
    Command::cargo_bin("vmux")
        .unwrap()
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("build"))
        .stdout(predicate::str::contains("internal").not());
}

#[test]
fn invalid_platforms_and_profiles_are_refused_before_repository_or_tool_access() {
    for args in [
        vec!["build", "-P", "invalid"],
        vec!["build", "-p", "invalid"],
        vec!["build", "--build-profile", "invalid"],
    ] {
        Command::cargo_bin("vmux")
            .unwrap()
            .args(args)
            .assert()
            .code(2);
    }
}

#[test]
#[cfg(unix)]
fn host_metadata_round_trips_native_arguments_and_refuses_invalid_identity() {
    let fixture = Fixture::new();
    let name = "Atlas \"Lab\" & $(touch unexpected)";
    let output = fixture
        .command()
        .args(["internal", "host-config"])
        .env("VMUX_HOST_NAME", name)
        .env("VMUX_HOST_NAMESPACE", "org.example.atlas")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let metadata: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(metadata["VMUX_HOST_NAME"], name);
    assert_eq!(
        metadata["VMUX_HOST_SERVICE_ID"],
        "org.example.atlas.service"
    );
    assert_eq!(metadata["VMUX_HOST_DATA_NAME"], "org.example.atlas");
    assert_eq!(metadata["VMUX_HOST_CAMERA"], "false");
    assert_eq!(metadata["VMUX_HOST_STABLE_ENDPOINT"], "");
    assert!(!fixture.root.join("unexpected").exists());
    for (key, value) in [
        ("VMUX_HOST_NAME", "Other"),
        ("VMUX_HOST_NAMESPACE", "org.example.other"),
        ("VMUX_HOST_DATA_NAME", "../Vmux"),
        ("VMUX_HOST_CAMERA", "yes"),
        ("VMUX_HOST_ICON", "missing-icon.icns"),
        ("VMUX_HOST_STABLE_ENDPOINT", "https://"),
        ("VMUX_HOST_STABLE_ENDPOINT", "https:///updates.json"),
        ("VMUX_HOST_STABLE_ENDPOINT", "https://?channel=stable"),
    ] {
        fixture
            .command()
            .args(["internal", "host-config"])
            .env(key, value)
            .assert()
            .failure();
    }
    assert!(!fixture.root.join("build.log").exists());
}

#[test]
#[cfg(unix)]
fn installed_tailwind_pin_is_recognized_when_ci_defaults_to_ansi_colors() {
    let fixture = Fixture::new();
    fixture.script("tailwindcss", "#!/bin/sh\nif [ -n \"${CI:-}\" ] && [ -z \"${NO_COLOR:-}\" ]; then\n  printf '\\033[34mv4.2.4\\033[39m\\n'\nelse\n  printf 'tailwindcss v4.2.4\\n'\nfi\n");
    fixture
        .command()
        .args(["internal", "install-tailwindcss"])
        .env("CI", "true")
        .env("GITHUB_ACTIONS", "true")
        .env_remove("NO_COLOR")
        .assert()
        .success();
    assert!(!fixture.root.join("build.log").exists());
}

#[test]
#[cfg(unix)]
fn cargo_cache_selection_never_combines_sccache_with_incremental_compilation() {
    for incremental in [None, Some("0"), Some("1")] {
        let fixture = Fixture::new();
        fixture.script("sccache", "#!/bin/sh\nexit 0\n");
        let mut command = fixture.command();
        command
            .args(["internal", "cargo", "--", "build"])
            .env_remove("VMUX_DISABLE_SCCACHE")
            .env_remove("RUSTC_WRAPPER")
            .env("CI", "false");
        match incremental {
            Some(value) => command.env("CARGO_INCREMENTAL", value),
            None => command.env_remove("CARGO_INCREMENTAL"),
        };
        command.assert().success();
    }
}

#[test]
#[cfg(target_os = "macos")]
fn custom_packages_preserve_product_identity_assets_and_service_namespace() {
    let fixture = Fixture::new();
    let name = "Atlas \"Lab\" & Co";
    std::fs::write(fixture.root.join("selected-tray.png"), "selected tray").unwrap();
    std::fs::write(fixture.root.join("selected-icon.icns"), "selected icon").unwrap();
    fixture
        .command()
        .args(["build", "-p", "local"])
        .env("VMUX_HOST_NAME", name)
        .env("VMUX_HOST_NAMESPACE", "org.example.atlas")
        .env("VMUX_HOST_ICON", "selected-icon.icns")
        .env("VMUX_HOST_TRAY_ICON", "selected-tray.png")
        .assert()
        .success();
    let app = fixture.target.join(format!("release/{name} (9999999).app"));
    let info = plist::Value::from_file(app.join("Contents/Info.plist")).unwrap();
    let info = info.as_dictionary().unwrap();
    assert_eq!(
        info["CFBundleIdentifier"].as_string(),
        Some("org.example.atlas.desktop.9999999")
    );
    assert_eq!(
        info["CFBundleName"].as_string(),
        Some(format!("{name} (main)").as_str())
    );
    let launch = plist::Value::from_file(
        app.join("Contents/Library/LaunchAgents/org.example.atlas.service.plist"),
    )
    .unwrap();
    let launch = launch.as_dictionary().unwrap();
    assert_eq!(
        launch["Label"].as_string(),
        Some("org.example.atlas.service.9999999")
    );
    assert_eq!(
        launch["BundleProgram"].as_string(),
        Some(
            format!("Contents/Library/LoginItems/{name} Service.app/Contents/MacOS/{name} Service")
                .as_str()
        )
    );
    assert_eq!(
        launch["StandardOutPath"].as_string(),
        Some("/tmp/org-example-atlas-service.log")
    );
    assert_eq!(
        std::fs::read(app.join("Contents/Resources/tray.png")).unwrap(),
        b"selected tray"
    );
    assert_eq!(
        std::fs::read(app.join("Contents/Resources/Vmux.icns")).unwrap(),
        b"selected icon"
    );
}

#[test]
fn cli_update_preferences_work_outside_a_checkout_and_manual_checks_use_the_selected_channel() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("updates");
    let curl = directory.path().join("curl");
    std::fs::write(&curl, "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$TEST_CURL_LOG\"\nprintf '%s' '{\"version\":\"v9.0.0\",\"cli\":{}}'\n").unwrap();
    std::fs::set_permissions(&curl, std::fs::Permissions::from_mode(0o755)).unwrap();
    Command::cargo_bin("vmux")
        .unwrap()
        .current_dir(directory.path())
        .env("VMUX_CLI_UPDATE_ROOT", &root)
        .env("CURL_BIN", &curl)
        .env("TEST_CURL_LOG", directory.path().join("curl.log"))
        .args(["update", "-c", "preview", "--auto", "off", "--check"])
        .timeout(std::time::Duration::from_secs(10))
        .assert()
        .success()
        .stdout(predicate::str::contains("v9.0.0"));
    let preferences: serde_json::Value =
        serde_json::from_slice(&std::fs::read(root.join("update.json")).unwrap()).unwrap();
    assert_eq!(preferences["channel"], "preview");
    assert_eq!(preferences["enabled"], false);
    let requests = std::fs::read_to_string(directory.path().join("curl.log")).unwrap();
    assert!(requests.contains("/nightly/updates-preview.json"));
    Command::cargo_bin("vmux")
        .unwrap()
        .current_dir(directory.path())
        .env("VMUX_CLI_UPDATE_ROOT", &root)
        .env("CURL_BIN", &curl)
        .args(["update", "--auto", "on"])
        .timeout(std::time::Duration::from_secs(10))
        .assert()
        .success();
    let preferences: serde_json::Value =
        serde_json::from_slice(&std::fs::read(root.join("update.json")).unwrap()).unwrap();
    assert_eq!(preferences["channel"], "preview");
    assert_eq!(preferences["enabled"], true);
    assert_eq!(
        std::fs::read_to_string(directory.path().join("curl.log")).unwrap(),
        requests
    );
}

#[test]
fn invalid_cli_update_channels_are_refused_before_storage_access() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("updates");
    Command::cargo_bin("vmux")
        .unwrap()
        .env("VMUX_CLI_UPDATE_ROOT", &root)
        .args(["update", "--channel", "nightly"])
        .assert()
        .code(2);
    assert!(!root.exists());
}

#[test]
#[cfg(not(feature = "runtime"))]
fn automatic_cli_check_keeps_machine_readable_command_output_on_stdout() {
    let directory = tempfile::tempdir().unwrap();
    let executable = directory.path().join("bin/vmux");
    std::fs::create_dir_all(executable.parent().unwrap()).unwrap();
    std::fs::copy(assert_cmd::cargo::cargo_bin("vmux"), &executable).unwrap();
    let curl = directory.path().join("curl");
    std::fs::write(
        &curl,
        format!(
            "#!/bin/sh\nprintf '%s' '{{\"version\":\"v{}\",\"cli\":{{}}}}'\n",
            env!("CARGO_PKG_VERSION")
        ),
    )
    .unwrap();
    std::fs::set_permissions(&curl, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut command = Command::new(executable);
    command
        .env("VMUX_CLI_UPDATE_ROOT", directory.path().join("updates"))
        .env("VMUX_UPDATE_PUBLIC_KEY", "fixture")
        .env("CURL_BIN", curl)
        .args([
            "internal",
            "nightly-version",
            "--",
            "0.0.34",
            "20261114",
            "1",
            "1",
        ])
        .timeout(std::time::Duration::from_secs(30));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1);
    let output = loop {
        match command.output() {
            Ok(output) => break output,
            Err(error)
                if error.raw_os_error() == Some(26) && std::time::Instant::now() < deadline =>
            {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(error) => panic!("CLI fixture could not start: {error}"),
        }
    };
    output
        .assert()
        .success()
        .stdout("0.0.35-nightly.20261114.1.1\n")
        .stderr(predicate::str::contains("CLI release:"));
}

#[test]
fn cli_update_lock_excludes_another_process_until_its_owner_releases_it() {
    let directory = tempfile::tempdir().unwrap();
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(directory.path().join("update.lock"))
        .unwrap();
    lock.try_lock().unwrap();
    let mut child = std::process::Command::new(assert_cmd::cargo::cargo_bin("vmux"))
        .env("VMUX_CLI_UPDATE_ROOT", directory.path())
        .args(["update", "--auto", "off"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!(child.try_wait().unwrap().is_none());
    assert!(!directory.path().join("update.json").exists());
    lock.unlock().unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert!(status.success());
            break;
        }
        if std::time::Instant::now() >= deadline {
            child.kill().unwrap();
            let _ = child.wait();
            panic!("CLI update did not resume after lock release");
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(directory.path().join("update.json").is_file());
}

#[test]
fn cli_update_cancellation_terminates_its_download_and_releases_the_installation_lock() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("updates");
    let curl = directory.path().join("curl");
    let started = directory.path().join("started");
    std::fs::write(
        &curl,
        "#!/bin/sh\nprintf '%s\\n' $$ > \"$TEST_STARTED\"\nsleep 60\nprintf '%s' '{}'\n",
    )
    .unwrap();
    std::fs::set_permissions(&curl, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut child = std::process::Command::new(assert_cmd::cargo::cargo_bin("vmux"))
        .env("VMUX_CLI_UPDATE_ROOT", &root)
        .env("CURL_BIN", &curl)
        .env("TEST_STARTED", &started)
        .args(["update", "--check"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !started.is_file() {
        if std::time::Instant::now() >= deadline {
            child.kill().unwrap();
            let _ = child.wait();
            panic!("CLI update never started its network request");
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let status = std::process::Command::new("/bin/kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(status.success());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert_eq!(status.code(), Some(143));
            break;
        }
        if std::time::Instant::now() >= deadline {
            child.kill().unwrap();
            let _ = child.wait();
            panic!("CLI update ignored cancellation");
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    Command::cargo_bin("vmux")
        .unwrap()
        .env("VMUX_CLI_UPDATE_ROOT", &root)
        .args(["update", "--auto", "off"])
        .timeout(std::time::Duration::from_secs(10))
        .assert()
        .success();
}

#[test]
fn both_branch_option_forms_refuse_a_missing_branch_without_changing_checkout() {
    for option in ["-b", "--branch"] {
        Command::cargo_bin("vmux")
            .unwrap()
            .args(["cache", option, "missing-dx-fixture-branch", "status"])
            .assert()
            .failure()
            .stderr(predicate::str::contains("Branch has no worktree"));
    }
}

#[test]
fn desktop_help_exposes_the_branch_without_launching() {
    Command::cargo_bin("vmux")
        .unwrap()
        .args(["desktop", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("[BRANCH]"))
        .stdout(predicate::str::contains("current checkout"))
        .stdout(predicate::str::contains("--no-build"));
    Command::cargo_bin("vmux")
        .unwrap()
        .args(["run", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("--no-build"));
}

#[test]
#[cfg(unix)]
fn positional_branches_refuse_a_missing_worktree_before_building_or_launching() {
    let fixture = Fixture::new();
    for command in ["build", "run", "desktop", "serve"] {
        fixture
            .command()
            .args([command, "missing-dx-fixture-branch"])
            .assert()
            .failure()
            .stderr(predicate::str::contains("Branch has no worktree"));
    }
    for command in ["build", "run"] {
        for option in ["-b", "--branch"] {
            fixture
                .command()
                .args([command, option, "missing-dx-fixture-branch"])
                .assert()
                .failure()
                .stderr(predicate::str::contains("Branch has no worktree"));
        }
        fixture
            .command()
            .args([command, "one-branch", "-b", "another-branch"])
            .assert()
            .failure()
            .stderr(predicate::str::contains(
                "Conflicting positional and option branch values",
            ));
    }
    assert!(!fixture.root.join("open.log").exists());
}

#[test]
#[cfg(unix)]
fn serve_uses_the_selected_website_and_development_profile() {
    let fixture = Fixture::new();
    std::fs::create_dir_all(fixture.root.join("website")).unwrap();
    std::fs::write(fixture.root.join("website/tailwind.input.css"), "fixture").unwrap();
    fixture.script("dx", r#"#!/bin/sh
if [ "$1" = --version ]; then printf 'dx 0.7.9\n'; exit 0; fi
printf '%s\n%s\n%s\n%s\n' "$PWD" "$*" "$VMUX_BUILD_PROFILE" "$VMUX_DX_PLATFORM" > "$TEST_ROOT/serve.log"
"#);
    fixture.script(
        "../dx-home/tools/binaryen-127/bin/wasm-opt",
        "#!/bin/sh\nprintf 'wasm-opt version 127\\n'\n",
    );
    fixture
        .command()
        .args(["serve", "main"])
        .env("DX_BIN", fixture.root.join("bin/dx"))
        .env("DX_HOME", fixture.root.join("dx-home"))
        .env("TAILWINDCSS_BIN", fixture.root.join("bin/tailwindcss"))
        .env("TEST_ROOT", &fixture.root)
        .env("VMUX_BUILD_PROFILE", "release")
        .assert()
        .success();
    let output = std::fs::read_to_string(fixture.root.join("serve.log")).unwrap();
    assert_eq!(
        output,
        format!(
            "{}\nserve --platform web\ndev\nweb\n",
            fixture
                .root
                .join("website")
                .canonicalize()
                .unwrap()
                .display()
        )
    );
    assert!(!fixture.root.join("open.log").exists());
}
