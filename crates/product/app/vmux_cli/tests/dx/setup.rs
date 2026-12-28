#[cfg(unix)]
use std::fs;

use predicates::str as predicate_str;

use super::*;

#[test]
fn setup_help_lists_non_interactive_and_yes_flags() {
    Command::cargo_bin("vmux")
        .unwrap()
        .args(["setup", "--help"])
        .assert()
        .success()
        .stdout(predicate_str::contains("--non-interactive"))
        .stdout(predicate_str::contains("-y, --yes"));
}

#[test]
#[cfg(unix)]
fn setup_runs_non_interactively_without_tty_and_with_explicit_flags() {
    for args in [
        &["setup"][..],
        &["setup", "--non-interactive"][..],
        &["setup", "-y"][..],
        &["setup", "--yes"][..],
    ] {
        let fixture = Fixture::new();
        let home = fixture.directory.path().join("home");
        fs::create_dir_all(
            home.join(".local/share/Chromium Embedded Framework.framework/Libraries"),
        )
        .unwrap();
        fixture
            .command()
            .env("HOME", &home)
            .args(args)
            .write_stdin("")
            .assert()
            .success();
    }
}

#[test]
#[cfg(unix)]
fn setup_hooks_installs_executable_pre_push_hook_in_git_common_dir() {
    let fixture = Fixture::new();
    fixture
        .command()
        .args(["internal", "setup-hooks"])
        .assert()
        .success();
    let hook = fixture.root.join(".git/hooks/pre-push");
    assert!(hook.is_file());
    let mode = fs::metadata(&hook).unwrap().permissions().mode();
    assert_ne!(mode & 0o111, 0);
    let body = fs::read_to_string(&hook).unwrap();
    assert!(body.contains("scripts/hooks/pre-push"));
}
