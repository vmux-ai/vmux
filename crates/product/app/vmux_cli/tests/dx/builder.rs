use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

fn write_executable(path: &Path, body: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn new_serve_and_bundle_help_describe_arguments() {
    for (cmd, expected) in [
        ("new", &["--template", "--path", "NAME"][..]),
        ("serve", &["--platform", "--release", "--root"][..]),
        ("bundle", &["--platform", "--debug", "--root"][..]),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_vmux"))
            .args([cmd, "--help"])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "cmd={cmd} stderr={}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        for flag in expected {
            assert!(stdout.contains(flag), "cmd={cmd} stdout={stdout}");
        }
    }
}

#[test]
fn vmux_new_scaffolds_desktop_project_outside_monorepo_and_rejects_non_empty_target() {
    let dir = vmux_test::TestTempDir::new("vmux-cli-dx-builder").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_vmux"))
        .current_dir(dir.path())
        .args(["new", "my_app", "--template", "desktop"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );

    let app_root = dir.path().join("my_app");
    let cargo_toml = std::fs::read_to_string(app_root.join("Cargo.toml")).unwrap();
    assert!(cargo_toml.contains("name = \"my_app\""), "{cargo_toml}");
    assert!(cargo_toml.contains("bevy_ecs = \"0.20\""), "{cargo_toml}");
    assert!(cargo_toml.contains("vmux_sdk"), "{cargo_toml}");
    assert!(
        cargo_toml.contains("features = [\"desktop\"]"),
        "{cargo_toml}"
    );

    let main_rs = std::fs::read_to_string(app_root.join("src/main.rs")).unwrap();
    assert!(main_rs.contains("fn main()"), "{main_rs}");
    assert!(
        main_rs.find("fn main()").unwrap() < main_rs.find("impl Plugin for").unwrap(),
        "{main_rs}"
    );
    assert!(
        !main_rs
            .lines()
            .any(|line| line.trim_start().starts_with("//")),
        "{main_rs}"
    );

    let tailwind = std::fs::read_to_string(app_root.join("assets/tailwind.css")).unwrap();
    assert_eq!(tailwind, "@import \"tailwindcss\";\n");
    let vmux_toml = std::fs::read_to_string(app_root.join("vmux.toml")).unwrap();
    assert!(vmux_toml.contains("name = \"my_app\""), "{vmux_toml}");
    assert!(vmux_toml.contains("[targets.desktop]"), "{vmux_toml}");
    assert!(app_root.join(".gitignore").is_file());

    let duplicate = Command::new(env!("CARGO_BIN_EXE_vmux"))
        .current_dir(dir.path())
        .args(["new", "my_app", "--template", "desktop"])
        .output()
        .unwrap();
    assert!(!duplicate.status.success());
    let stderr = String::from_utf8_lossy(&duplicate.stderr);
    assert!(stderr.contains("not empty"), "{stderr}");
}

#[test]
fn vmux_serve_runs_external_app_with_tailwind_watch_hot_reload_and_clean_teardown() {
    let dir = vmux_test::TestTempDir::new("vmux-cli-dx-builder").unwrap();
    let app_parent = dir.path().join("projects");
    std::fs::create_dir_all(&app_parent).unwrap();

    let scaffold = Command::new(env!("CARGO_BIN_EXE_vmux"))
        .current_dir(dir.path())
        .args([
            "new",
            "demo_app",
            "--template",
            "desktop",
            "--path",
            app_parent.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        scaffold.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&scaffold.stderr)
    );

    let app_root = app_parent.join("demo_app").canonicalize().unwrap();
    let bin_dir = dir.path().join("bin");
    let tw_path = bin_dir.join("tailwindcss");
    let cargo_path = bin_dir.join("cargo");
    let log = dir.path().join("serve.log");
    let watch_pid_file = dir.path().join("watch.pid");

    write_executable(
        &tw_path,
        r#"#!/bin/sh
set -eu
is_watch=0
out=""
prev=""
for arg in "$@"; do
  if [ "$arg" = "--watch" ]; then is_watch=1; fi
  if [ "$prev" = "-o" ]; then out="$arg"; fi
  prev="$arg"
done
if [ "$is_watch" = "1" ]; then
  printf '%s\n' "$$" > "$TEST_WATCH_PID"
  printf 'WATCH|%s|%s\n' "$PWD" "$*" >> "$TEST_LOG"
  while true; do sleep 1; done
fi
printf 'dev-css\n' > "$out"
printf 'COMPILE|%s|%s\n' "$PWD" "$*" >> "$TEST_LOG"
"#,
    );

    write_executable(
        &cargo_path,
        r#"#!/bin/sh
set -eu
tries=0
while [ ! -s "$TEST_WATCH_PID" ] && [ "$tries" -lt 100 ]; do
  sleep 0.02
  tries=$((tries + 1))
done
test -s "$TEST_WATCH_PID"
test -f "$TEST_APP_ROOT/assets/tailwind.out.css"
printf 'CARGO|%s|%s|%s|%s|%s\n' "$PWD" "${TAILWINDCSS:-}" "${TAILWINDCSS_BIN:-}" "${VMUX_HOT_RELOAD:-}" "$*" >> "$TEST_LOG"
"#,
    );

    let output = Command::new(env!("CARGO_BIN_EXE_vmux"))
        .current_dir(&app_root)
        .args(["serve", "--", "--port", "9001"])
        .env("CARGO_BIN", &cargo_path)
        .env("PATH", format!("{}:/usr/bin:/bin", bin_dir.display()))
        .env("CARGO_TARGET_DIR", dir.path().join("target"))
        .env("TEST_APP_ROOT", &app_root)
        .env("TEST_LOG", &log)
        .env("TEST_WATCH_PID", &watch_pid_file)
        .env_remove("TAILWINDCSS")
        .env_remove("TAILWINDCSS_BIN")
        .env_remove("VMUX_HOT_RELOAD")
        .env_remove("VMUX_SKIP_DX_BUILD")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stdout={}\nstderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let recorded = std::fs::read_to_string(&log).unwrap();
    let lines: Vec<&str> = recorded.lines().collect();
    assert_eq!(lines.len(), 3, "{recorded}");
    assert_eq!(
        lines[0],
        format!(
            "COMPILE|{}|-i assets/tailwind.css -o assets/tailwind.out.css",
            app_root.display()
        )
    );
    let expected_watch = format!(
        "WATCH|{}|-i assets/tailwind.css -o assets/tailwind.out.css --watch",
        app_root.display()
    );
    let concurrent = &lines[1..];
    assert!(
        concurrent.contains(&expected_watch.as_str()),
        "missing expected watch line `{expected_watch}` in:\n{recorded}"
    );
    let expected_tw = tw_path.canonicalize().unwrap();
    let cargo_line = concurrent
        .iter()
        .find(|line| line.starts_with("CARGO|"))
        .unwrap_or_else(|| panic!("missing CARGO line in:\n{recorded}"));
    let cargo_parts: Vec<&str> = cargo_line.split('|').collect();
    assert_eq!(cargo_parts.len(), 6, "{recorded}");
    assert_eq!(cargo_parts[0], "CARGO");
    assert_eq!(
        std::path::Path::new(cargo_parts[1]).canonicalize().unwrap(),
        app_root
    );
    assert_eq!(
        std::path::Path::new(cargo_parts[2]).canonicalize().unwrap(),
        expected_tw
    );
    assert_eq!(
        std::path::Path::new(cargo_parts[3]).canonicalize().unwrap(),
        expected_tw
    );
    assert_eq!(cargo_parts[4], "1");
    assert_eq!(cargo_parts[5], "run -- --port 9001");

    let watch_pid: i32 = std::fs::read_to_string(&watch_pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let alive = unsafe { libc::kill(watch_pid, 0) } == 0;
    assert!(
        !alive,
        "tailwindcss --watch process {watch_pid} must be terminated on serve exit"
    );
}

#[test]
fn vmux_bundle_compiles_minified_tailwind_and_builds_release_binary() {
    let dir = vmux_test::TestTempDir::new("vmux-cli-dx-builder").unwrap();
    let scaffold = Command::new(env!("CARGO_BIN_EXE_vmux"))
        .current_dir(dir.path())
        .args(["new", "release_app", "--template", "desktop"])
        .output()
        .unwrap();
    assert!(scaffold.status.success());

    let app_root = dir.path().join("release_app").canonicalize().unwrap();
    let bin_dir = dir.path().join("bin");
    let tw_path = bin_dir.join("tailwindcss");
    let cargo_path = bin_dir.join("cargo");
    let log = dir.path().join("bundle.log");

    write_executable(
        &tw_path,
        r#"#!/bin/sh
set -eu
out=""
prev=""
for arg in "$@"; do
  if [ "$prev" = "-o" ]; then out="$arg"; fi
  prev="$arg"
done
printf 'minified-css\n' > "$out"
printf 'TW|%s|%s\n' "$PWD" "$*" >> "$TEST_LOG"
"#,
    );

    write_executable(
        &cargo_path,
        r#"#!/bin/sh
set -eu
test -f "$TEST_APP_ROOT/assets/tailwind.out.css"
printf 'CARGO|%s|%s\n' "$PWD" "$*" >> "$TEST_LOG"
"#,
    );

    let output = Command::new(env!("CARGO_BIN_EXE_vmux"))
        .current_dir(&app_root)
        .args(["bundle", "--platform", "macos"])
        .env("CARGO_BIN", &cargo_path)
        .env("PATH", format!("{}:/usr/bin:/bin", bin_dir.display()))
        .env("CARGO_TARGET_DIR", dir.path().join("target"))
        .env("TEST_APP_ROOT", &app_root)
        .env("TEST_LOG", &log)
        .env_remove("TAILWINDCSS")
        .env_remove("TAILWINDCSS_BIN")
        .env_remove("VMUX_SKIP_DX_BUILD")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stdout={}\nstderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("Bundled release_app (macos, release)"),
        "{stdout}"
    );
    assert!(stdout.contains("tailwind.out.css"), "{stdout}");

    let recorded = std::fs::read_to_string(&log).unwrap();
    let lines: Vec<&str> = recorded.lines().collect();
    assert_eq!(lines.len(), 2, "{recorded}");
    assert_eq!(
        lines[0],
        format!(
            "TW|{}|-i assets/tailwind.css -o assets/tailwind.out.css --minify",
            app_root.display()
        )
    );
    assert_eq!(
        lines[1],
        format!("CARGO|{}|build --release", app_root.display())
    );
    assert_eq!(
        std::fs::read_to_string(app_root.join("assets/tailwind.out.css")).unwrap(),
        "minified-css\n"
    );

    std::fs::write(
        app_root.join("Packager.toml"),
        "productName = \"Release\"\n",
    )
    .unwrap();
    std::fs::remove_file(&log).unwrap();
    let packaged = Command::new(env!("CARGO_BIN_EXE_vmux"))
        .current_dir(&app_root)
        .args(["bundle", "--platform", "macos"])
        .env("CARGO_BIN", &cargo_path)
        .env("PATH", format!("{}:/usr/bin:/bin", bin_dir.display()))
        .env("CARGO_TARGET_DIR", dir.path().join("target"))
        .env("TEST_APP_ROOT", &app_root)
        .env("TEST_LOG", &log)
        .env_remove("TAILWINDCSS")
        .env_remove("TAILWINDCSS_BIN")
        .env_remove("VMUX_SKIP_DX_BUILD")
        .output()
        .unwrap();
    assert!(
        packaged.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&packaged.stderr)
    );
    let recorded = std::fs::read_to_string(&log).unwrap();
    let lines: Vec<&str> = recorded.lines().collect();
    assert_eq!(lines.len(), 3, "{recorded}");
    assert_eq!(
        lines[2],
        format!(
            "CARGO|{}|packager --release --formats app",
            app_root.display()
        )
    );
}

#[test]
fn external_scaffolded_app_runs_build_run_cache_and_lint_without_monorepo_or_cef() {
    let dir = vmux_test::TestTempDir::new("vmux-cli-dx-builder").unwrap();
    let app_parent = dir.path().join("external");
    std::fs::create_dir_all(&app_parent).unwrap();

    let scaffold = Command::new(env!("CARGO_BIN_EXE_vmux"))
        .current_dir(dir.path())
        .args([
            "new",
            "hello_sdk",
            "--template",
            "desktop",
            "--path",
            app_parent.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        scaffold.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&scaffold.stderr)
    );

    let app_root = app_parent.join("hello_sdk").canonicalize().unwrap();
    let target = dir.path().join("target");
    let bin_dir = dir.path().join("bin");
    let log = dir.path().join("ops.log");
    let ran = dir.path().join("app-ran");

    write_executable(
        &bin_dir.join("rustc"),
        "#!/bin/sh\nprintf 'rustc 1.90.0 fixture\\n'\n",
    );

    write_executable(
        &bin_dir.join("tailwindcss"),
        r#"#!/bin/sh
set -eu
out=""
prev=""
for arg in "$@"; do
  if [ "$prev" = "-o" ]; then out="$arg"; fi
  prev="$arg"
done
printf 'tw-ok\n' > "$out"
printf 'TW|%s\n' "$*" >> "$TEST_LOG"
"#,
    );

    write_executable(
        &bin_dir.join("cargo"),
        r#"#!/bin/sh
set -eu
printf 'CARGO|%s\n' "$*" >> "$TEST_LOG"
case "$1" in
  build)
    mkdir -p "$CARGO_TARGET_DIR/debug"
    cat > "$CARGO_TARGET_DIR/debug/hello_sdk" <<'APP'
#!/bin/sh
printf 'ran-hello-sdk\n' > "$TEST_RAN"
APP
    chmod +x "$CARGO_TARGET_DIR/debug/hello_sdk"
    ;;
  fmt|clippy)
    exit 0
    ;;
esac
"#,
    );

    let base_cmd = |args: &[&str]| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_vmux"));
        cmd.current_dir(&app_root)
            .args(args)
            .env("CARGO_BIN", bin_dir.join("cargo"))
            .env("PATH", format!("{}:/usr/bin:/bin", bin_dir.display()))
            .env("CARGO_TARGET_DIR", &target)
            .env("VMUX_BUILD_STORAGE_MIN_GIB", "0")
            .env("VMUX_BUILD_STORAGE_WARN_GIB", "0")
            .env("VMUX_DISABLE_SCCACHE", "1")
            .env("TEST_LOG", &log)
            .env("TEST_RAN", &ran)
            .env_remove("TAILWINDCSS")
            .env_remove("TAILWINDCSS_BIN")
            .env_remove("VMUX_SKIP_DX_BUILD")
            .env_remove("VMUX_TARGET_LOCK_OWNER_PID")
            .env_remove("VMUX_TARGET_LOCK_TARGET");
        cmd.output().unwrap()
    };

    let build = base_cmd(&["build"]);
    assert!(
        build.status.success(),
        "build stdout={}\nstderr={}",
        String::from_utf8_lossy(&build.stdout),
        String::from_utf8_lossy(&build.stderr)
    );
    assert!(target.join("debug/hello_sdk").is_file());
    assert!(target.join("debug/.vmux-dev-ready").is_file());

    let run = base_cmd(&["run", "--no-build"]);
    assert!(
        run.status.success(),
        "run stdout={}\nstderr={}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(
        std::fs::read_to_string(&ran).unwrap().trim(),
        "ran-hello-sdk"
    );

    let cache_status = base_cmd(&["cache", "status"]);
    assert!(
        cache_status.status.success(),
        "cache status stderr={}",
        String::from_utf8_lossy(&cache_status.stderr)
    );

    let cache_clean = base_cmd(&["cache", "clean"]);
    assert!(
        cache_clean.status.success(),
        "cache clean stderr={}",
        String::from_utf8_lossy(&cache_clean.stderr)
    );

    let lint = base_cmd(&["lint"]);
    assert!(
        lint.status.success(),
        "lint stdout={}\nstderr={}",
        String::from_utf8_lossy(&lint.stdout),
        String::from_utf8_lossy(&lint.stderr)
    );

    let recorded = std::fs::read_to_string(&log).unwrap();
    assert!(
        recorded.contains("CARGO|build -p hello_sdk --bin hello_sdk"),
        "{recorded}"
    );
    assert!(
        recorded.contains("CARGO|fmt --all -- --check"),
        "{recorded}"
    );
    assert!(
        recorded.contains("CARGO|clippy --workspace --all-targets -- -D warnings"),
        "{recorded}"
    );
    assert!(!recorded.contains("vmux_desktop"), "{recorded}");
    assert!(!recorded.contains("bevy_cef"), "{recorded}");
}

#[test]
fn invalid_vmux_toml_fails_fast_with_actionable_diagnostic() {
    let dir = vmux_test::TestTempDir::new("vmux-cli-dx-builder").unwrap();
    let root = dir.path().join("broken_app");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("vmux.toml"), "[project]\nname = \"\"\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_vmux"))
        .current_dir(&root)
        .args(["build"])
        .env("VMUX_BUILD_STORAGE_MIN_GIB", "0")
        .env("VMUX_BUILD_STORAGE_WARN_GIB", "0")
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("project.name"), "{stderr}");
}
