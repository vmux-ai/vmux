use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};

struct ExampleWorkspace {
    directory: vmux_test::TestTempDir,
    root: PathBuf,
}

impl ExampleWorkspace {
    fn new() -> Self {
        let directory = vmux_test::TestTempDir::new("vmux-cli-dx-example").unwrap();
        let root = directory.path().join("workspace");
        std::fs::create_dir_all(root.join("crates/product/app/vmux_cli")).unwrap();
        std::fs::create_dir_all(root.join("examples")).unwrap();
        std::fs::create_dir_all(root.join("bin")).unwrap();
        let root = root.canonicalize().unwrap();
        std::fs::write(
            root.join("vmux.toml"),
            "[project]\nname = \"fixture\"\nkind = \"workspace\"\n",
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
        let cargo_path = root.join("bin/cargo");
        std::fs::write(
            &cargo_path,
            "#!/bin/sh\nset -eu\nprintf 'ARGS:%s\\n' \"$*\"\nprintf 'HEADLESS:%s\\n' \"${VMUX_EXAMPLE_HEADLESS:-}\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&cargo_path, std::fs::Permissions::from_mode(0o755)).unwrap();
        Self { directory, root }
    }

    fn run(&self, args: &[&str]) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_vmux"));
        command
            .current_dir(&self.root)
            .args(args)
            .env("CARGO_BIN", self.root.join("bin/cargo"))
            .env("CARGO_TARGET_DIR", self.directory.path().join("target"))
            .env("VMUX_BUILD_STORAGE_MIN_GIB", "0")
            .env("VMUX_BUILD_STORAGE_WARN_GIB", "0")
            .env_remove("VMUX_EXAMPLE_HEADLESS");
        command.output().unwrap()
    }
}

#[test]
fn example_help_describes_arguments() {
    let output = Command::new(env!("CARGO_BIN_EXE_vmux"))
        .args(["example", "--help"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("--list"), "{stdout}");
    assert!(stdout.contains("--headless"), "{stdout}");
    assert!(stdout.contains("--root"), "{stdout}");
    assert!(stdout.contains("NAME"), "{stdout}");
}

#[test]
fn example_list_and_no_args_print_grouped_examples() {
    let workspace = ExampleWorkspace::new();
    for args in [
        &[
            "example",
            "--list",
            "--root",
            workspace.root.to_str().unwrap(),
        ][..],
        &["example", "--root", workspace.root.to_str().unwrap()][..],
    ] {
        let output = workspace.run(args);
        assert!(output.status.success(), "{:?}", output);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(stdout.contains("apps:\n"), "{stdout}");
        assert!(stdout.contains("features:\n"), "{stdout}");
        assert!(stdout.contains("primitives:\n"), "{stdout}");
        assert!(stdout.contains("desktop_counter (counter)"), "{stdout}");
        assert!(stdout.contains("[window]"), "{stdout}");
        assert!(stdout.contains("feature_project (project)"), "{stdout}");
        assert!(stdout.contains("[feature-project]"), "{stdout}");
        assert!(stdout.contains("panes"), "{stdout}");
    }
}

#[test]
fn example_unknown_and_ambiguous_names_return_helpful_errors() {
    let workspace = ExampleWorkspace::new();
    let unknown = workspace.run(&[
        "example",
        "nonexistent_example",
        "--root",
        workspace.root.to_str().unwrap(),
    ]);
    assert!(!unknown.status.success(), "{:?}", unknown);
    let stderr = String::from_utf8_lossy(&unknown.stderr);
    assert!(
        stderr.contains("Unknown example 'nonexistent_example'"),
        "{stderr}"
    );
    assert!(stderr.contains("vmux example --list"), "{stderr}");

    let ambiguous = workspace.run(&[
        "example",
        "task",
        "--root",
        workspace.root.to_str().unwrap(),
    ]);
    assert!(!ambiguous.status.success(), "{:?}", ambiguous);
    let stderr = String::from_utf8_lossy(&ambiguous.stderr);
    assert!(stderr.contains("Ambiguous example 'task'"), "{stderr}");
    assert!(stderr.contains("async_task"), "{stderr}");
    assert!(stderr.contains("io_task"), "{stderr}");
}

#[test]
fn example_resolves_short_name_features_headless_and_forwarded_args() {
    let workspace = ExampleWorkspace::new();
    let output = workspace.run(&[
        "example",
        "counter",
        "--headless",
        "--root",
        workspace.root.to_str().unwrap(),
        "--",
        "--flag",
        "value",
    ]);
    assert!(output.status.success(), "{:?}", output);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains(
            "ARGS:run -p vmux_examples --example desktop_counter --features window -- --flag value"
        ),
        "{stdout}"
    );
    assert!(stdout.contains("HEADLESS:1"), "{stdout}");

    let plain = workspace.run(&["example", "tui", "--root", workspace.root.to_str().unwrap()]);
    assert!(plain.status.success(), "{:?}", plain);
    let stdout = String::from_utf8_lossy(&plain.stdout);
    assert!(
        stdout.contains("ARGS:run -p vmux_examples --example tui\n"),
        "{stdout}"
    );
    assert!(stdout.contains("HEADLESS:\n"), "{stdout}");
}
