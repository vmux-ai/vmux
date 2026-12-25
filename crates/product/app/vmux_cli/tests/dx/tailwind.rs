use super::*;

#[test]
fn example_auto_detects_and_compiles_tailwind_and_propagates_env_to_cargo() {
    let directory = vmux_test::TestTempDir::new("vmux-cli-dx-tailwind").unwrap();
    let root = directory.path().join("workspace");
    std::fs::create_dir_all(root.join("crates/product/app/vmux_cli")).unwrap();
    std::fs::create_dir_all(root.join("examples/assets")).unwrap();
    std::fs::create_dir_all(root.join("bin")).unwrap();
    let root = root.canonicalize().unwrap();
    std::fs::write(
        root.join("vmux.toml"),
        "[project]\nname = \"fixture\"\nkind = \"workspace\"\n\n[[assets.tailwind]]\nplatform = \"example\"\ndir = \"examples\"\n",
    )
    .unwrap();
    std::fs::write(
        root.join("crates/product/app/vmux_cli/Cargo.toml"),
        "[package]\nname = \"vmux_cli\"\nversion = \"0.0.35\"\n",
    )
    .unwrap();
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(4)
        .unwrap();
    std::fs::copy(
        source.join("examples/Cargo.toml"),
        root.join("examples/Cargo.toml"),
    )
    .unwrap();
    std::fs::write(
        root.join("examples/assets/index.css"),
        "@import \"tailwindcss\";\n",
    )
    .unwrap();

    let tw_path = root.join("bin/tailwindcss");
    std::fs::write(
        &tw_path,
        r#"#!/bin/sh
set -eu
out=""
prev=""
for arg in "$@"; do
  if [ "$prev" = "-o" ]; then out="$arg"; fi
  prev="$arg"
done
printf 'compiled-css\n' > "$out"
printf 'TW|%s|%s\n' "$PWD" "$*" >> "$TEST_ORDER_LOG"
"#,
    )
    .unwrap();
    std::fs::set_permissions(&tw_path, std::fs::Permissions::from_mode(0o755)).unwrap();

    let cargo_path = root.join("bin/cargo");
    std::fs::write(
        &cargo_path,
        r#"#!/bin/sh
set -eu
test -f "$TEST_ROOT/examples/assets/tailwind.out.css"
printf 'CARGO|%s|%s\n' "${TAILWINDCSS:-}" "${TAILWINDCSS_BIN:-}" >> "$TEST_ORDER_LOG"
"#,
    )
    .unwrap();
    std::fs::set_permissions(&cargo_path, std::fs::Permissions::from_mode(0o755)).unwrap();

    let log = root.join("order.log");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_vmux"))
        .current_dir(&root)
        .args(["example", "counter", "--root", root.to_str().unwrap()])
        .env("CARGO_BIN", &cargo_path)
        .env(
            "PATH",
            format!("{}:/usr/bin:/bin", root.join("bin").display()),
        )
        .env("CARGO_TARGET_DIR", directory.path().join("target"))
        .env("VMUX_BUILD_STORAGE_MIN_GIB", "0")
        .env("VMUX_BUILD_STORAGE_WARN_GIB", "0")
        .env("TEST_ROOT", &root)
        .env("TEST_ORDER_LOG", &log)
        .env_remove("TAILWINDCSS")
        .env_remove("TAILWINDCSS_BIN")
        .env_remove("VMUX_SKIP_DX_BUILD")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );

    let recorded = std::fs::read_to_string(&log).unwrap();
    let lines: Vec<&str> = recorded.lines().collect();
    assert_eq!(lines.len(), 2, "{recorded}");
    assert_eq!(
        lines[0],
        format!(
            "TW|{}|-i assets/index.css -o assets/tailwind.out.css",
            root.join("examples").display()
        )
    );
    assert_eq!(
        lines[1],
        format!("CARGO|{}|{}", tw_path.display(), tw_path.display())
    );
    assert_eq!(
        std::fs::read_to_string(root.join("examples/assets/tailwind.out.css")).unwrap(),
        "compiled-css\n"
    );
}

#[test]
fn example_skips_tailwind_when_no_tailwind_directive_or_config_exists() {
    let directory = vmux_test::TestTempDir::new("vmux-cli-dx-tailwind").unwrap();
    let root = directory.path().join("workspace");
    std::fs::create_dir_all(root.join("crates/product/app/vmux_cli")).unwrap();
    std::fs::create_dir_all(root.join("examples/assets")).unwrap();
    std::fs::create_dir_all(root.join("bin")).unwrap();
    let root = root.canonicalize().unwrap();
    std::fs::write(
        root.join("vmux.toml"),
        "[project]\nname = \"fixture\"\nkind = \"workspace\"\n\n[[assets.tailwind]]\nplatform = \"example\"\ndir = \"examples\"\n",
    )
    .unwrap();
    std::fs::write(
        root.join("crates/product/app/vmux_cli/Cargo.toml"),
        "[package]\nname = \"vmux_cli\"\nversion = \"0.0.35\"\n",
    )
    .unwrap();
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(4)
        .unwrap();
    std::fs::copy(
        source.join("examples/Cargo.toml"),
        root.join("examples/Cargo.toml"),
    )
    .unwrap();
    std::fs::write(
        root.join("examples/assets/index.css"),
        "body { color: inherit; }\n",
    )
    .unwrap();

    let cargo_path = root.join("bin/cargo");
    std::fs::write(
        &cargo_path,
        "#!/bin/sh\nset -eu\nprintf 'TW_ENV:%s|%s\\n' \"${TAILWINDCSS:-}\" \"${TAILWINDCSS_BIN:-}\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&cargo_path, std::fs::Permissions::from_mode(0o755)).unwrap();

    let output = std::process::Command::new(env!("CARGO_BIN_EXE_vmux"))
        .current_dir(&root)
        .args(["example", "tui", "--root", root.to_str().unwrap()])
        .env("CARGO_BIN", &cargo_path)
        .env("PATH", "/usr/bin:/bin")
        .env("CARGO_TARGET_DIR", directory.path().join("target"))
        .env("VMUX_BUILD_STORAGE_MIN_GIB", "0")
        .env("VMUX_BUILD_STORAGE_WARN_GIB", "0")
        .env_remove("TAILWINDCSS")
        .env_remove("TAILWINDCSS_BIN")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("TW_ENV:|\n"), "{stdout}");
    assert!(!root.join("examples/assets/tailwind.out.css").exists());
}

#[test]
#[cfg(target_os = "macos")]
fn build_auto_detects_tailwind_compiles_before_cargo_and_propagates_env() {
    let fixture = Fixture::new();
    let ui_assets = fixture.root.join("crates/sdk/vmux_ui/assets");
    std::fs::create_dir_all(&ui_assets).unwrap();
    std::fs::write(ui_assets.join("index.css"), "@import \"tailwindcss\";\n").unwrap();

    let tw_log = fixture.root.join("tailwind.log");
    let cargo_env_log = fixture.root.join("cargo-tailwind.log");
    fixture.script(
        "tailwindcss",
        r#"#!/bin/sh
set -eu
out=""
prev=""
for arg in "$@"; do
  if [ "$prev" = "-o" ]; then out="$arg"; fi
  prev="$arg"
done
if [ -n "$out" ]; then
  printf 'compiled-ui-css\n' > "$out"
fi
printf '%s|%s\n' "$PWD" "$*" >> "$TEST_TW_LOG"
"#,
    );
    fixture.script(
        "cargo",
        r#"#!/bin/sh
set -eu
case "$1" in
  -V|--version) printf 'cargo 1.90.0\n'; exit 0 ;;
  build|rustc)
    test -f "$TEST_UI_OUT"
    printf '%s|%s\n' "${TAILWINDCSS:-}" "${TAILWINDCSS_BIN:-}" >> "$TEST_CARGO_TW_LOG"
    output="$CARGO_TARGET_DIR/${CARGO_BUILD_TARGET:+$CARGO_BUILD_TARGET/}debug"
    mkdir -p "$output"
    for binary in vmux vmux_vm vmux_service vmux_desktop bevy_cef_debug_render_process; do
      printf '#!/bin/sh\nexit 0\n' > "$output/$binary"
      chmod +x "$output/$binary"
    done
    ;;
  *) exit 0 ;;
esac
"#,
    );

    let expected_tw = fixture.root.join("bin/tailwindcss").canonicalize().unwrap();
    let expected_ui_root = fixture
        .root
        .join("crates/sdk/vmux_ui")
        .canonicalize()
        .unwrap();
    let ui_out = ui_assets.join("tailwind.out.css");

    fixture
        .command()
        .args(["build"])
        .env("TEST_TW_LOG", &tw_log)
        .env("TEST_CARGO_TW_LOG", &cargo_env_log)
        .env("TEST_UI_OUT", &ui_out)
        .env_remove("TAILWINDCSS")
        .env_remove("TAILWINDCSS_BIN")
        .env_remove("VMUX_SKIP_DX_BUILD")
        .assert()
        .success();

    let tw_recorded = std::fs::read_to_string(&tw_log).unwrap();
    assert_eq!(
        tw_recorded.trim(),
        format!(
            "{}|-i assets/index.css -o assets/tailwind.out.css",
            expected_ui_root.display()
        )
    );
    assert_eq!(
        std::fs::read_to_string(&ui_out).unwrap(),
        "compiled-ui-css\n"
    );

    let cargo_recorded = std::fs::read_to_string(&cargo_env_log).unwrap();
    assert!(!cargo_recorded.trim().is_empty());
    for line in cargo_recorded.lines() {
        let (tw, tw_bin) = line.split_once('|').unwrap();
        assert_eq!(
            std::path::Path::new(tw).canonicalize().unwrap(),
            expected_tw
        );
        assert_eq!(
            std::path::Path::new(tw_bin).canonicalize().unwrap(),
            expected_tw
        );
    }
}

#[test]
#[cfg(target_os = "macos")]
fn build_skips_tailwind_when_no_tailwind_config_or_css_exists() {
    let fixture = Fixture::new();
    std::fs::remove_file(fixture.root.join("bin/tailwindcss")).unwrap();
    fixture
        .command()
        .args(["build"])
        .env_remove("TAILWINDCSS")
        .env_remove("TAILWINDCSS_BIN")
        .assert()
        .success();
    assert!(
        !fixture
            .root
            .join("crates/sdk/vmux_ui/assets/tailwind.out.css")
            .exists()
    );
}

#[test]
#[cfg(target_os = "macos")]
fn desktop_auto_build_compiles_minified_tailwind_and_propagates_env() {
    let fixture = Fixture::new();
    let ui_assets = fixture.root.join("crates/sdk/vmux_ui/assets");
    std::fs::create_dir_all(&ui_assets).unwrap();
    std::fs::write(ui_assets.join("index.css"), "@import \"tailwindcss\";\n").unwrap();

    let tw_log = fixture.root.join("tailwind-local.log");
    let custom_tw = fixture.root.join("bin/custom-tailwind");
    std::fs::write(
        &custom_tw,
        r#"#!/bin/sh
set -eu
out=""
prev=""
for arg in "$@"; do
  if [ "$prev" = "-o" ]; then out="$arg"; fi
  prev="$arg"
done
if [ -n "$out" ]; then
  printf 'minified-css\n' > "$out"
fi
printf '%s\n' "$*" >> "$TEST_TW_LOG"
"#,
    )
    .unwrap();
    std::fs::set_permissions(&custom_tw, std::fs::Permissions::from_mode(0o755)).unwrap();

    fixture
        .command()
        .args(["desktop", "main", "-p", "local"])
        .env("TAILWINDCSS", &custom_tw)
        .env("TEST_TW_LOG", &tw_log)
        .env_remove("TAILWINDCSS_BIN")
        .env_remove("VMUX_SKIP_DX_BUILD")
        .assert()
        .success();

    let tw_recorded = std::fs::read_to_string(&tw_log).unwrap();
    assert_eq!(
        tw_recorded.trim(),
        "-i assets/index.css -o assets/tailwind.out.css --minify"
    );
    assert_eq!(
        std::fs::read_to_string(ui_assets.join("tailwind.out.css")).unwrap(),
        "minified-css\n"
    );
    assert!(fixture.root.join("open.log").is_file());
}
