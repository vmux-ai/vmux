use assert_cmd::Command;
use predicates::prelude::*;

#[test]
fn tui_lists_and_persists_desktop_themes_and_refuses_non_tty_interactive_launch() {
    let directory = vmux_test::TestTempDir::new("vmux-cli-tui").unwrap();
    let config = directory.path().join("tui.ron");
    Command::cargo_bin("vmux")
        .unwrap()
        .env("VMUX_CLI_TUI_CONFIG", &config)
        .env_remove("VMUX_TUI_THEME")
        .args(["tui", "--list-themes"])
        .assert()
        .success()
        .stdout(predicate::str::contains("catppuccin-mocha"))
        .stdout(predicate::str::contains("tokyo-night"))
        .stdout(predicate::str::contains("dracula"))
        .stdout(predicate::str::contains("rose-pine"))
        .stdout(predicate::str::contains("kanagawa"));
    Command::cargo_bin("vmux")
        .unwrap()
        .env("VMUX_CLI_TUI_CONFIG", &config)
        .env_remove("VMUX_TUI_THEME")
        .args(["tui", "--theme", "tokyo-night"])
        .assert()
        .success()
        .stdout(predicate::str::contains("tokyo-night"));
    let saved = std::fs::read_to_string(&config).unwrap();
    assert!(
        saved.contains("theme: \"tokyo-night\""),
        "unexpected saved tui.ron:\n{saved}"
    );
    let listed = Command::cargo_bin("vmux")
        .unwrap()
        .env("VMUX_CLI_TUI_CONFIG", &config)
        .env_remove("VMUX_TUI_THEME")
        .args(["tui", "--list-themes"])
        .output()
        .unwrap();
    assert!(
        listed.status.success(),
        "{}",
        String::from_utf8_lossy(&listed.stderr)
    );
    let listed_stdout = String::from_utf8_lossy(&listed.stdout);
    assert!(
        listed_stdout
            .lines()
            .any(|line| line.contains('★') && line.contains("tokyo-night")),
        "expected star marker on tokyo-night line, got:\n{listed_stdout}"
    );
    Command::cargo_bin("vmux")
        .unwrap()
        .env("VMUX_CLI_TUI_CONFIG", &config)
        .args(["tui"])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "Interactive TUI requires a terminal",
        ));
}

#[test]
fn tui_git_and_open_subcommands_validate_help_routes_and_non_tty_refusal() {
    Command::cargo_bin("vmux")
        .unwrap()
        .args(["tui", "git", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("--view"))
        .stdout(predicate::str::contains("--commit"))
        .stdout(predicate::str::contains("--no-mouse"));

    Command::cargo_bin("vmux")
        .unwrap()
        .args(["tui", "open", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("<URL>"));

    let unsupported = Command::cargo_bin("vmux")
        .unwrap()
        .args(["tui", "open", "https://example.com"])
        .output()
        .unwrap();
    assert!(!unsupported.status.success());
    let stderr = String::from_utf8_lossy(&unsupported.stderr);
    assert!(
        stderr.contains("unsupported TUI page URL") && stderr.contains("git://"),
        "unexpected stderr: {stderr}"
    );
    assert!(!unsupported.stdout.contains(&0x1b));

    let non_tty_git = Command::cargo_bin("vmux")
        .unwrap()
        .args(["tui", "git", "--view", "commits"])
        .output()
        .unwrap();
    assert!(!non_tty_git.status.success());
    let git_stderr = String::from_utf8_lossy(&non_tty_git.stderr);
    assert!(
        git_stderr.contains("requires an interactive terminal (TTY)"),
        "unexpected stderr: {git_stderr}"
    );
    assert!(!non_tty_git.stdout.contains(&0x1b));

    let non_tty_open = Command::cargo_bin("vmux")
        .unwrap()
        .args(["tui", "open", "git:///tmp/example"])
        .output()
        .unwrap();
    assert!(!non_tty_open.status.success());
    let open_stderr = String::from_utf8_lossy(&non_tty_open.stderr);
    assert!(
        open_stderr.contains("requires an interactive terminal (TTY)"),
        "unexpected stderr: {open_stderr}"
    );
    assert!(!non_tty_open.stdout.contains(&0x1b));
}

#[test]
fn start_and_tui_start_subcommands_validate_help_and_non_tty_refusal() {
    Command::cargo_bin("vmux")
        .unwrap()
        .args(["start", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("--agent"))
        .stdout(predicate::str::contains("--model"))
        .stdout(predicate::str::contains("--mode"))
        .stdout(predicate::str::contains("--resume"))
        .stdout(predicate::str::contains("--continue"))
        .stdout(predicate::str::contains("--no-mouse"));

    Command::cargo_bin("vmux")
        .unwrap()
        .args(["tui", "start", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("--agent"))
        .stdout(predicate::str::contains("--resume"));

    let non_tty_start = Command::cargo_bin("vmux")
        .unwrap()
        .args(["start", "--agent", "claude"])
        .output()
        .unwrap();
    assert!(
        non_tty_start.status.success(),
        "unexpected stderr: {}",
        String::from_utf8_lossy(&non_tty_start.stderr)
    );
    let start_stdout = String::from_utf8_lossy(&non_tty_start.stdout);
    assert!(
        start_stdout.contains("workspace:") && start_stdout.contains("agent: claude"),
        "unexpected stdout: {start_stdout}"
    );
    assert!(!non_tty_start.stdout.contains(&0x1b));

    let non_tty_tui_start = Command::cargo_bin("vmux")
        .unwrap()
        .args(["tui", "start", "--agent", "claude"])
        .output()
        .unwrap();
    assert!(!non_tty_tui_start.status.success());
    let tui_start_stderr = String::from_utf8_lossy(&non_tty_tui_start.stderr);
    assert!(
        tui_start_stderr.contains("requires a terminal (TTY)"),
        "unexpected stderr: {tui_start_stderr}"
    );
    assert!(!non_tty_tui_start.stdout.contains(&0x1b));

    let non_tty_interactive_start = Command::cargo_bin("vmux")
        .unwrap()
        .args(["start", "--interactive", "--agent", "claude"])
        .output()
        .unwrap();
    assert!(!non_tty_interactive_start.status.success());
    let interactive_stderr = String::from_utf8_lossy(&non_tty_interactive_start.stderr);
    assert!(
        interactive_stderr.contains("requires an interactive terminal (TTY)"),
        "unexpected stderr: {interactive_stderr}"
    );
    assert!(!non_tty_interactive_start.stdout.contains(&0x1b));

    let non_tty_open_start = Command::cargo_bin("vmux")
        .unwrap()
        .args(["tui", "open", "vmux://start/"])
        .output()
        .unwrap();
    assert!(!non_tty_open_start.status.success());
    let open_stderr = String::from_utf8_lossy(&non_tty_open_start.stderr);
    assert!(
        open_stderr.contains("requires an interactive terminal (TTY)"),
        "unexpected stderr: {open_stderr}"
    );
    assert!(!non_tty_open_start.stdout.contains(&0x1b));
}
