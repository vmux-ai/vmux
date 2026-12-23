use super::*;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

#[cfg(unix)]
struct CaptureFixture {
    app: bevy_app::App,
}

#[cfg(unix)]
#[derive(bevy_ecs::prelude::Resource)]
struct CaptureInput {
    name: String,
    body: String,
}

#[cfg(unix)]
#[derive(bevy_ecs::prelude::Resource)]
struct CapturePaths {
    _directory: tempfile::TempDir,
    shell: std::path::PathBuf,
    pid: std::path::PathBuf,
}

#[cfg(unix)]
struct CaptureFixturePlugin;

#[cfg(unix)]
impl bevy_app::Plugin for CaptureFixturePlugin {
    fn build(&self, app: &mut bevy_app::App) {
        app.init_resource::<CaptureProcess>()
            .add_systems(bevy_app::Startup, create)
            .add_systems(bevy_app::Update, observe);
    }
}

#[cfg(unix)]
fn create(input: bevy_ecs::prelude::Res<CaptureInput>, mut commands: bevy_ecs::prelude::Commands) {
    commands.insert_resource(CapturePaths::new(&input.name, &input.body));
}

#[cfg(unix)]
#[derive(bevy_ecs::prelude::Resource, Default)]
struct CaptureProcess(Option<libc::pid_t>);

#[cfg(unix)]
fn observe(
    paths: bevy_ecs::prelude::Res<CapturePaths>,
    mut process: bevy_ecs::prelude::ResMut<CaptureProcess>,
) {
    if let Ok(text) = std::fs::read_to_string(&paths.pid)
        && let Ok(pid) = text.parse::<libc::pid_t>()
        && pid > 0
    {
        process.0 = Some(pid);
    }
}

#[cfg(unix)]
impl CapturePaths {
    fn new(name: &str, body: &str) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let shell = directory.path().join(name);
        let pid = directory.path().join("pid");
        let quoted = pid.to_string_lossy().replace('\'', "'\\''");
        std::fs::write(
            &shell,
            format!("#!/bin/sh\nprintf '%s' $$ > '{quoted}'\n{body}\n"),
        )
        .unwrap();
        std::fs::set_permissions(&shell, std::fs::Permissions::from_mode(0o755)).unwrap();
        Self {
            _directory: directory,
            shell,
            pid,
        }
    }
}

#[cfg(unix)]
impl CaptureFixture {
    fn new(name: &str, body: &str) -> Self {
        let mut app = bevy_app::App::new();
        app.insert_resource(CaptureInput {
            name: name.to_string(),
            body: body.to_string(),
        })
        .add_plugins(CaptureFixturePlugin);
        app.update();
        Self { app }
    }

    fn paths(&self) -> &CapturePaths {
        self.app.world().resource::<CapturePaths>()
    }

    fn process(&mut self) -> libc::pid_t {
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        loop {
            self.app.update();
            if let Some(pid) = self.app.world().resource::<CaptureProcess>().0 {
                return pid;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "fixture child must report its owned PID"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

#[cfg(unix)]
#[test]
fn oversized_pty_output_is_refused_and_the_owned_child_is_reaped() {
    let mut fixture = CaptureFixture::new("flood-shell", "exec head -c 2097152 /dev/zero");
    assert!(
        LoginShellEnvironment::capture_via_pty(
            fixture.paths().shell.to_str().unwrap(),
            &CancelToken::none()
        )
        .is_none()
    );
    let pid = fixture.process();
    assert_eq!(
        unsafe { libc::kill(pid, 0) },
        -1,
        "owned capture child must already be reaped"
    );
}

#[cfg(unix)]
#[test]
fn configuration_probe_cancellation_drains_and_reaps_before_capture() {
    let mut fixture = CaptureFixture::new("nu", "exec sleep 600");
    let runtime = vmux_job::BlockingRuntime::default();
    let shell = fixture.paths().shell.to_string_lossy().into_owned();
    let mut task = runtime
        .spawn_process_with_cancel(None, move |cancel| {
            LoginShellEnvironment::capture_via_pty(&shell, &cancel)
        })
        .unwrap();
    let pid = fixture.process();
    task.cancel();
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while !task.is_finished() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(1));
    }
    let canceled_before_timeout = task.is_finished();
    if !canceled_before_timeout {
        if let Ok(pid) = u32::try_from(pid) {
            vmux_job::process::ProcessGroup::kill_pid(pid);
        }
        let cleanup = std::time::Instant::now() + Duration::from_secs(3);
        while !task.is_finished() && std::time::Instant::now() < cleanup {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    assert!(
        task.is_finished(),
        "fixture native operation must drain even after a failed assertion"
    );
    assert!(
        canceled_before_timeout,
        "cancellation must not wait for configuration probe timeout"
    );
    assert_eq!(
        unsafe { libc::kill(pid, 0) },
        -1,
        "owned configuration process must be reaped"
    );
}

#[cfg(unix)]
#[test]
fn canceled_initial_capture_does_not_poison_later_native_cache_reads() {
    let mut blocked = CaptureFixture::new("nu", "exec sleep 600");
    let successful = CaptureFixture::new(
        "ready-shell",
        &format!("printf '%s\n' '{ENV_BEGIN}' 'VMUX_CAPTURE_FIXTURE=retained' '{ENV_END}'"),
    );
    let cache = std::sync::Arc::new(EnvironmentCache::native());
    let captured = cache.clone();
    let shell = blocked.paths().shell.to_string_lossy().into_owned();
    let runtime = vmux_job::BlockingRuntime::default();
    let mut task = runtime
        .spawn_process_with_cancel(None, move |cancel| captured.get(&shell, &cancel).to_vec())
        .unwrap();
    let pid = blocked.process();
    task.cancel();
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while !task.is_finished() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(1));
    }
    let canceled = task.is_finished();
    if !canceled {
        if let Ok(pid) = u32::try_from(pid) {
            vmux_job::process::ProcessGroup::kill_pid(pid);
        }
        let cleanup = std::time::Instant::now() + Duration::from_secs(3);
        while !task.is_finished() && std::time::Instant::now() < cleanup {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    assert!(
        task.is_finished(),
        "fixture must drain its native capture before release"
    );
    assert!(
        canceled,
        "cancellation must terminate the first native capture"
    );
    let expected = [("VMUX_CAPTURE_FIXTURE".to_string(), "retained".to_string())];
    assert_eq!(
        cache.get(
            successful.paths().shell.to_str().unwrap(),
            &CancelToken::none(),
        ),
        expected
    );
    assert_eq!(
        cache.get(
            blocked.paths().shell.to_str().unwrap(),
            &CancelToken::none(),
        ),
        expected,
        "a successful snapshot stays cached"
    );
}

#[cfg(unix)]
#[test]
fn configuration_probe_waits_for_delayed_descendant_output_and_eof() {
    let fixture = CaptureFixture::new(
        "nu",
        "printf '%s\n' /fixture/env.nu; (sleep 0.1; printf '%s\n' /fixture/config.nu) &",
    );
    assert_eq!(
        LoginShellEnvironment::nu_config_paths(fixture.paths().shell.to_str().unwrap()),
        Some(("/fixture/env.nu".into(), "/fixture/config.nu".into()))
    );
}

#[cfg(unix)]
#[test]
fn pty_capture_retains_sparse_environment_output_until_stream_completion() {
    let fixture = CaptureFixture::new(
        "delayed-shell",
        &format!(
            "trap '' HUP; printf '%s\n' '{ENV_BEGIN}'; (sleep 0.1; printf '%s\n' 'VMUX_CAPTURE_FIXTURE=delayed' '{ENV_END}') & wait"
        ),
    );
    assert_eq!(
        LoginShellEnvironment::capture_via_pty(
            fixture.paths().shell.to_str().unwrap(),
            &CancelToken::none(),
        ),
        Some(vec![("VMUX_CAPTURE_FIXTURE".into(), "delayed".into())])
    );
}

#[test]
fn parse_env_splits_on_first_equals() {
    let out = b"PATH=/usr/bin:/bin\nKEY=a=b=c\nEMPTY=\nnovalue\n=novalue\n";
    assert_eq!(
        LoginShellEnvironment::parse(out),
        vec![
            ("PATH".to_string(), "/usr/bin:/bin".to_string()),
            ("KEY".to_string(), "a=b=c".to_string()),
            ("EMPTY".to_string(), String::new()),
        ]
    );
}

#[test]
fn merge_overrides_existing_keys_keeping_order() {
    let mut env = vec![
        ("VIBE_MCP_SERVERS".to_string(), "[...]".to_string()),
        ("ANTHROPIC_FOUNDRY_API_KEY".to_string(), "stale".to_string()),
        ("ANTHROPIC_FOUNDRY_API_KEY".to_string(), "fresh".to_string()),
        ("PATH".to_string(), "/login/bin".to_string()),
    ];
    LoginShellEnvironment::dedup(&mut env);
    assert_eq!(
        env,
        vec![
            ("VIBE_MCP_SERVERS".to_string(), "[...]".to_string()),
            ("ANTHROPIC_FOUNDRY_API_KEY".to_string(), "fresh".to_string()),
            ("PATH".to_string(), "/login/bin".to_string()),
        ]
    );
}

#[test]
fn extract_env_ignores_noise_outside_sentinels() {
    let raw = format!(
        "Welcome banner\r\nuser@host prompt $\r\n{ENV_BEGIN}\r\nPATH=/usr/bin:/bin\r\nFOO=bar\r\n{ENV_END}\r\nexit noise\r\n"
    );
    assert_eq!(
        LoginShellEnvironment::extract(raw.as_bytes()),
        vec![
            ("PATH".to_string(), "/usr/bin:/bin".to_string()),
            ("FOO".to_string(), "bar".to_string()),
        ]
    );
}

#[test]
fn extract_env_finds_marker_with_prompt_prefix() {
    let raw = format!("host% {ENV_BEGIN}\nKEY=val\n{ENV_END}\n");
    assert_eq!(
        LoginShellEnvironment::extract(raw.as_bytes()),
        vec![("KEY".to_string(), "val".to_string())]
    );
}

#[test]
fn extract_env_without_markers_is_empty() {
    let raw = b"PATH=/usr/bin\nFOO=bar\n";
    assert!(LoginShellEnvironment::extract(raw).is_empty());
}

#[cfg(unix)]
#[test]
fn pty_capture_reads_env_from_login_shell() {
    let shell = ["/bin/zsh", "/bin/bash", "/bin/sh"]
        .into_iter()
        .find(|path| Path::new(path).exists())
        .expect("a POSIX login shell should exist on unix");
    let env = LoginShellEnvironment::capture(shell);
    assert!(
        env.iter().any(|(key, _)| key == "PATH"),
        "expected PATH in env captured from {shell}, got {} vars",
        env.len()
    );
}

#[test]
fn profile_credentials_cannot_escape_through_explicit_agent_environment() {
    let directory = tempfile::tempdir().unwrap();
    let first_home = directory.path().join("profiles/first/home");
    let second_home = directory.path().join("profiles/second/home");
    for home in [&first_home, &second_home] {
        let environment = LoginShellEnvironment::isolated(
            home,
            [
                ("VIBE_HOME".into(), "/personal/vibe".into()),
                ("VIBE_TEST_DISABLE_KEYRING".into(), "0".into()),
                ("PATH".into(), "/usr/bin:/bin".into()),
            ],
        );
        let mut command = Command::new("/usr/bin/printenv");
        command
            .env_clear()
            .envs(environment.clone())
            .env("HOME", "/personal")
            .env("XDG_CONFIG_HOME", "/personal/config")
            .env("CODEX_HOME", "/personal/codex")
            .env("CLAUDE_CONFIG_DIR", "/personal/claude")
            .env("CLAUDE_SECURESTORAGE_CONFIG_DIR", "/personal/credentials")
            .env("VIBE_HOME", "/personal/vibe")
            .env("VIBE_TEST_DISABLE_KEYRING", "0")
            .env("BROWSER", "scoped-browser-command");
        LoginShellEnvironment::protect_configuration(&mut command, &environment);
        let result = command.output().unwrap();
        assert!(result.status.success());
        let output = String::from_utf8(result.stdout).unwrap();
        assert!(output.contains(&format!("VIBE_HOME={}\n", home.join(".vibe").display())));
        assert!(output.contains("VIBE_TEST_DISABLE_KEYRING=1\n"));
        assert!(output.contains(&format!("CODEX_HOME={}\n", home.join(".codex").display())));
        for key in ["CLAUDE_CONFIG_DIR", "CLAUDE_SECURESTORAGE_CONFIG_DIR"] {
            assert!(output.contains(&format!("{key}={}\n", home.join(".claude").display())));
        }
        assert!(output.contains("BROWSER=scoped-browser-command\n"));
        assert!(!output.contains("/personal"));
    }
}

#[test]
fn isolated_agent_environment_replaces_dotfile_paths_and_omits_unrelated_credentials() {
    let fixture = std::path::Path::new("/fixture/home");
    let environment = LoginShellEnvironment::isolated(
        fixture,
        [
            ("HOME".into(), "/real/home".into()),
            ("XDG_CONFIG_HOME".into(), "/real/config".into()),
            ("CARGO_HOME".into(), "/real/cargo".into()),
            ("PATH".into(), "/usr/bin:/bin".into()),
            ("VMUX_DATA_DIR".into(), "/fixture/data".into()),
            ("VMUX_PROFILE".into(), "onboarding".into()),
            (
                "AWS_SECRET_ACCESS_KEY".into(),
                "must-not-be-inherited".into(),
            ),
        ],
    );
    let mut command = Command::new("/usr/bin/printenv");
    command.env_clear().envs(environment.clone());
    let output = command.output().unwrap();
    assert!(output.status.success());
    let output = String::from_utf8(output.stdout).unwrap();
    assert!(output.contains(&format!("HOME={}\n", fixture.display())));
    assert!(!output.contains("/real/config"));
    assert!(!output.contains("/real/cargo"));
    assert!(!output.contains("AWS_SECRET_ACCESS_KEY"));
    assert!(output.contains("PATH=/usr/bin:/bin\n"));
    assert!(output.contains("VMUX_DATA_DIR=/fixture/data\n"));
    assert!(output.contains("VMUX_PROFILE=onboarding\n"));
    assert!(output.contains("RUSTUP_HOME=/real/home/.rustup\n"));
    assert!(output.contains("CARGO_HOME=/fixture/home/.cargo\n"));
    let mut pty = CommandBuilder::new("/usr/bin/printenv");
    pty.cwd(std::env::temp_dir());
    pty.env("AWS_SECRET_ACCESS_KEY", "must-not-be-inherited");
    LoginShellEnvironment::isolate_pty(&mut pty, &environment);
    let pair = NativePtySystem::default()
        .openpty(PtySize::default())
        .unwrap();
    let mut reader = pair.master.try_clone_reader().unwrap();
    let mut child = pair.slave.spawn_command(pty).unwrap();
    drop(pair.slave);
    let mut output = String::new();
    reader.read_to_string(&mut output).unwrap();
    assert!(child.wait().unwrap().success());
    assert!(output.contains("HOME=/fixture/home"));
    assert!(!output.contains("AWS_SECRET_ACCESS_KEY"));
}

#[test]
fn isolated_installation_can_use_the_installed_toolchain_without_host_cargo_configuration() {
    let active = Command::new("rustup")
        .args(["show", "active-toolchain"])
        .output()
        .unwrap();
    assert!(active.status.success());
    let output = String::from_utf8(active.stdout).unwrap();
    let toolchain = output.split_whitespace().next().unwrap();
    let home = std::env::temp_dir().join(format!("vmux-rustup-fixture-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let environment = LoginShellEnvironment::isolated(&home, std::env::vars());
    let output = Command::new("rustup")
        .args(["run", toolchain, "rustc", "--version"])
        .current_dir(&home)
        .env_clear()
        .envs(environment)
        .output()
        .unwrap();
    std::fs::remove_dir_all(home).unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8(output.stdout)
            .unwrap()
            .starts_with("rustc ")
    );
}
