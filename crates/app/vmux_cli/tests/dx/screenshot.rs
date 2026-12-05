use std::path::PathBuf;
use std::process::{Command, Output};

struct ScreenshotWorkspace {
    directory: tempfile::TempDir,
    root: PathBuf,
}

impl ScreenshotWorkspace {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("workspace");
        std::fs::create_dir_all(root.join("crates/app/vmux_cli")).unwrap();
        let root = root.canonicalize().unwrap();
        std::fs::write(
            root.join("crates/app/vmux_cli/Cargo.toml"),
            "[package]\nname = \"vmux_cli\"\nversion = \"0.0.35\"\n",
        )
        .unwrap();
        Self { directory, root }
    }

    fn run(&self, args: &[&str]) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_vmux"));
        command
            .current_dir(&self.root)
            .args(args)
            .env("CARGO_TARGET_DIR", self.directory.path().join("target"))
            .env("VMUX_BUILD_STORAGE_MIN_GIB", "0")
            .env("VMUX_BUILD_STORAGE_WARN_GIB", "0");
        command.output().unwrap()
    }
}

#[test]
fn dx_screenshot_help_describes_studio_options() {
    let output = Command::new(env!("CARGO_BIN_EXE_vmux"))
        .args(["dx", "screenshot", "--help"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output);
    let stdout = String::from_utf8_lossy(&output.stdout);
    for expected in [
        "--out",
        "--preset",
        "--all",
        "--page",
        "--no-stage",
        "--theme",
        "--wallpaper",
        "--padding",
        "--app",
        "--pid",
        "--settle-ms",
        "--list-presets",
    ] {
        assert!(
            stdout.contains(expected),
            "missing {expected} in:\n{stdout}"
        );
    }
}

#[test]
fn dx_screenshot_list_presets_prints_catalog_without_capturing() {
    let workspace = ScreenshotWorkspace::new();
    let output = workspace.run(&[
        "dx",
        "screenshot",
        "--list-presets",
        "--root",
        workspace.root.to_str().unwrap(),
    ]);
    assert!(output.status.success(), "{:?}", output);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let rows: Vec<(&str, &str, &str, &str)> = stdout
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let mut parts = line.split_whitespace();
            (
                parts.next().unwrap(),
                parts.next().unwrap(),
                parts.next().unwrap(),
                parts.next().unwrap(),
            )
        })
        .collect();
    let expected = vec![
        (
            "hero",
            "website/public/vmux-demo.jpg",
            "backdrop=os",
            "theme=dark",
        ),
        (
            "hero-png",
            "website/public/vmux-demo.png",
            "backdrop=os",
            "theme=dark",
        ),
        (
            "hero-light",
            "website/public/vmux-demo-light.png",
            "backdrop=os",
            "theme=light",
        ),
        (
            "workspace-overview",
            "website/public/screenshots/workspace-overview.png",
            "backdrop=os",
            "theme=dark",
        ),
        (
            "browser-shared",
            "website/public/screenshots/browser-shared.png",
            "backdrop=os",
            "theme=dark",
        ),
        (
            "agents-approval",
            "website/public/screenshots/agents-approval.png",
            "backdrop=os",
            "theme=dark",
        ),
        (
            "code-and-git",
            "website/public/screenshots/code-and-git.png",
            "backdrop=os",
            "theme=dark",
        ),
        (
            "containers-vm",
            "website/public/screenshots/containers-vm.png",
            "backdrop=os",
            "theme=dark",
        ),
        (
            "layout-panes",
            "website/public/screenshots/layout-panes.png",
            "backdrop=os",
            "theme=dark",
        ),
        (
            "projects-sessions",
            "website/public/screenshots/projects-sessions.png",
            "backdrop=os",
            "theme=dark",
        ),
        (
            "remote-iphone",
            "website/public/screenshots/remote-iphone.png",
            "backdrop=os",
            "theme=dark",
        ),
    ];
    assert_eq!(rows, expected, "unexpected catalog:\n{stdout}");
}

#[test]
fn dx_screenshot_rejects_invalid_option_combinations_before_capture() {
    let workspace = ScreenshotWorkspace::new();
    let root = workspace.root.to_str().unwrap();

    let bad_ext = workspace.run(&["dx", "screenshot", "--out", "shot.gif", "--root", root]);
    assert!(!bad_ext.status.success(), "{:?}", bad_ext);
    assert!(String::from_utf8_lossy(&bad_ext.stderr).contains("Unsupported screenshot extension"));

    let bad_all = workspace.run(&[
        "dx",
        "screenshot",
        "--all",
        "--out",
        "one.png",
        "--root",
        root,
    ]);
    assert!(!bad_all.status.success(), "{:?}", bad_all);
    assert!(String::from_utf8_lossy(&bad_all.stderr).contains("Cannot combine --all with --out"));
}
