use std::fs;

use assert_cmd::Command;
use predicates::prelude::PredicateBooleanExt;
use predicates::str as predicate_str;

#[cfg(unix)]
#[test]
fn tools_adopt_and_apply_manage_home_links() {
    let temp = vmux_test::TempDir::new("vmux-cli-tool").unwrap();
    let home = temp.path().join("home");
    let config = home.join(".config/nushell/config.nu");
    fs::create_dir_all(config.parent().unwrap()).unwrap();
    fs::write(&config, "echo hi").unwrap();

    let mut adopt = Command::cargo_bin("vmux").unwrap();
    adopt
        .env("HOME", &home)
        .args([
            "tools",
            "adopt",
            config.to_str().unwrap(),
            "--package",
            "shell",
        ])
        .assert()
        .success()
        .stdout(predicate_str::contains(
            ".vmux/tools/dotfiles/shell/.config/nushell/config.nu",
        ));

    assert!(config.symlink_metadata().unwrap().file_type().is_symlink());
    fs::remove_file(&config).unwrap();

    let mut apply = Command::cargo_bin("vmux").unwrap();
    apply
        .env("HOME", &home)
        .args(["tools", "apply"])
        .assert()
        .success()
        .stdout(predicate_str::contains("linked 1 file(s)"));

    assert!(config.symlink_metadata().unwrap().file_type().is_symlink());
    assert_eq!(fs::read_to_string(config).unwrap(), "echo hi");
}

#[test]
fn tools_import_adopts_existing_brewfile() {
    let temp = vmux_test::TempDir::new("vmux-cli-tool").unwrap();
    let home = temp.path().join("home");
    let brewfile = temp.path().join("Brewfile");
    fs::create_dir_all(&home).unwrap();
    fs::write(&brewfile, "brew \"ripgrep\"\ncask \"ghostty\"\n").unwrap();

    Command::cargo_bin("vmux")
        .unwrap()
        .env("HOME", &home)
        .args(["tools", "import", "homebrew", brewfile.to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicate_str::contains("1 formulae and 1 casks"));
    Command::cargo_bin("vmux")
        .unwrap()
        .env("HOME", &home)
        .args(["tools", "status"])
        .assert()
        .success()
        .stdout(
            predicate_str::contains("homebrew-formula (1)")
                .and(predicate_str::contains("homebrew-cask (1)")),
        );
}
