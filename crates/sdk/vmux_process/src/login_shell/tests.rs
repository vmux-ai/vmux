use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::process;
#[cfg(unix)]
use std::time::Instant;

#[cfg(unix)]
use bevy_ecs::prelude::{Commands, Res, ResMut};
#[cfg(unix)]
use vmux_job::Lane;
#[cfg(unix)]
use vmux_job::process::ProcessGroup;

use super::*;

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
    shell: PathBuf,
    pid: PathBuf,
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
fn create(input: Res<CaptureInput>, mut commands: Commands) {
    commands.insert_resource(CapturePaths::new(&input.name, &input.body));
}

#[cfg(unix)]
#[derive(bevy_ecs::prelude::Resource, Default)]
struct CaptureProcess(Option<libc::pid_t>);

#[cfg(unix)]
fn observe(paths: Res<CapturePaths>, mut process: ResMut<CaptureProcess>) {
    if let Ok(text) = fs::read_to_string(&paths.pid)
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
        fs::write(
            &shell,
            format!("#!/bin/sh\nprintf '%s' $$ > '{quoted}'\n{body}\n"),
        )
        .unwrap();
        fs::set_permissions(&shell, fs::Permissions::from_mode(0o755)).unwrap();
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
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            self.app.update();
            if let Some(pid) = self.app.world().resource::<CaptureProcess>().0 {
                return pid;
            }
            assert!(
                Instant::now() < deadline,
                "fixture child must report its owned PID"
            );
            thread::sleep(Duration::from_millis(1));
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
            &CancelToken::default()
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
    let runtime = vmux_job::WorkerRuntime::default();
    let shell = fixture.paths().shell.to_string_lossy().into_owned();
    let mut task = vmux_job::WorkerTask::try_from((
        &runtime.0,
        Lane::Process,
        None,
        move |cancel| LoginShellEnvironment::capture_via_pty(&shell, &cancel),
        true,
    ))
    .unwrap();
    let pid = fixture.process();
    let () = (&mut task).into();
    let deadline = Instant::now() + Duration::from_secs(3);
    while !bool::from(&task) && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(1));
    }
    let canceled_before_timeout = bool::from(&task);
    if !canceled_before_timeout {
        if let Ok(pid) = u32::try_from(pid)
            && let Ok(group) = ProcessGroup::try_from(pid)
        {
            let _ = <()>::try_from(&group);
        }
        let cleanup = Instant::now() + Duration::from_secs(3);
        while !bool::from(&task) && Instant::now() < cleanup {
            thread::sleep(Duration::from_millis(1));
        }
    }
    assert!(
        bool::from(&task),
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
    let cache: &'static EnvironmentCache = Box::leak(Box::new(EnvironmentCache {
        values: OnceLock::new(),
        capture: Mutex::new(()),
        allow_isolation: false,
    }));
    let shell = blocked.paths().shell.to_string_lossy().into_owned();
    let runtime = vmux_job::WorkerRuntime::default();
    let mut task = vmux_job::WorkerTask::try_from((
        &runtime.0,
        Lane::Process,
        None,
        move |cancel| {
            LoginShellEnvironment::from((cache, shell.as_str(), &cancel))
                .entries
                .to_vec()
        },
        true,
    ))
    .unwrap();
    let pid = blocked.process();
    let () = (&mut task).into();
    let deadline = Instant::now() + Duration::from_secs(3);
    while !bool::from(&task) && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(1));
    }
    let canceled = bool::from(&task);
    if !canceled {
        if let Ok(pid) = u32::try_from(pid)
            && let Ok(group) = ProcessGroup::try_from(pid)
        {
            let _ = <()>::try_from(&group);
        }
        let cleanup = Instant::now() + Duration::from_secs(3);
        while !bool::from(&task) && Instant::now() < cleanup {
            thread::sleep(Duration::from_millis(1));
        }
    }
    assert!(
        bool::from(&task),
        "fixture must drain its native capture before release"
    );
    assert!(
        canceled,
        "cancellation must terminate the first native capture"
    );
    let expected = [("VMUX_CAPTURE_FIXTURE".to_string(), "retained".to_string())];
    assert_eq!(
        LoginShellEnvironment::from((
            cache,
            successful.paths().shell.to_str().unwrap(),
            &CancelToken::default(),
        ))
        .entries,
        expected
    );
    assert_eq!(
        LoginShellEnvironment::from((
            cache,
            blocked.paths().shell.to_str().unwrap(),
            &CancelToken::default(),
        ))
        .entries,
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
            &CancelToken::default(),
        ),
        Some(vec![("VMUX_CAPTURE_FIXTURE".into(), "delayed".into())])
    );
}

#[test]
fn parse_env_splits_on_first_equals() {
    let raw = format!(
        "{ENV_BEGIN}\nPATH=/usr/bin:/bin\nKEY=a=b=c\nEMPTY=\nnovalue\n=novalue\n{ENV_END}\n"
    );
    assert_eq!(
        Vec::from(CapturedEnvironment(raw.as_bytes())),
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
        ("VMUX_MERGE_FIRST".to_string(), "[...]".to_string()),
        ("VMUX_MERGE_DUP".to_string(), "stale".to_string()),
        ("VMUX_MERGE_DUP".to_string(), "fresh".to_string()),
        ("VMUX_MERGE_LAST".to_string(), "/login/bin".to_string()),
    ];
    let _ = LoginShellEnvironment::from((&mut env, "/bin/sh"));
    let subset: Vec<(String, String)> = env
        .into_iter()
        .filter(|(key, _)| key.starts_with("VMUX_MERGE_"))
        .collect();
    assert_eq!(
        subset,
        vec![
            ("VMUX_MERGE_FIRST".to_string(), "[...]".to_string()),
            ("VMUX_MERGE_DUP".to_string(), "fresh".to_string()),
            ("VMUX_MERGE_LAST".to_string(), "/login/bin".to_string()),
        ]
    );
}

#[test]
fn extract_env_ignores_noise_outside_sentinels() {
    let raw = format!(
        "Welcome banner\r\nuser@host prompt $\r\n{ENV_BEGIN}\r\nPATH=/usr/bin:/bin\r\nFOO=bar\r\n{ENV_END}\r\nexit noise\r\n"
    );
    assert_eq!(
        Vec::from(CapturedEnvironment(raw.as_bytes())),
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
        Vec::from(CapturedEnvironment(raw.as_bytes())),
        vec![("KEY".to_string(), "val".to_string())]
    );
}

#[test]
fn extract_env_without_markers_is_empty() {
    let raw = b"PATH=/usr/bin\nFOO=bar\n";
    assert!(Vec::from(CapturedEnvironment(raw)).is_empty());
}

#[cfg(unix)]
#[test]
fn pty_capture_reads_env_from_login_shell() {
    let shell = ["/bin/zsh", "/bin/bash", "/bin/sh"]
        .into_iter()
        .find(|path| Path::new(path).exists())
        .expect("a POSIX login shell should exist on unix");
    let cache: &'static EnvironmentCache = Box::leak(Box::new(EnvironmentCache {
        values: OnceLock::new(),
        capture: Mutex::new(()),
        allow_isolation: true,
    }));
    let env = LoginShellEnvironment::from((cache, shell, &CancelToken::default())).entries;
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
        let environment = Vec::from(IsolatedEnvironment(
            home,
            vec![
                ("VIBE_HOME".into(), "/personal/vibe".into()),
                ("VIBE_TEST_DISABLE_KEYRING".into(), "0".into()),
                ("PATH".into(), "/usr/bin:/bin".into()),
            ],
        ));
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
        let _ = usize::from(IsolatedCommand(&mut command, environment.as_slice()));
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
    let fixture = Path::new("/fixture/home");
    let environment = Vec::from(IsolatedEnvironment(
        fixture,
        vec![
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
    ));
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
    pty.cwd(env::temp_dir());
    pty.env("AWS_SECRET_ACCESS_KEY", "must-not-be-inherited");
    let _ = usize::from(IsolatedPty(&mut pty, environment.as_slice()));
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
    let home = env::temp_dir().join(format!("vmux-rustup-fixture-{}", process::id()));
    fs::create_dir_all(&home).unwrap();
    let environment = Vec::from(IsolatedEnvironment(&home, env::vars().collect()));
    let output = Command::new("rustup")
        .args(["run", toolchain, "rustc", "--version"])
        .current_dir(&home)
        .env_clear()
        .envs(environment)
        .output()
        .unwrap();
    fs::remove_dir_all(home).unwrap();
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
