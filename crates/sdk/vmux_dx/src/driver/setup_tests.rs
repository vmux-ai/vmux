use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::Command;

use vmux_tui_dom::ThemePreset;

use super::setup::{SetupPrompt, SetupWorktree};
use crate::environment::Environment;
use crate::repository::Checkout;
use crate::tui_render::TerminalMode;

fn test_mode() -> TerminalMode {
    TerminalMode {
        interactive: true,
        color: false,
        width: 80,
        theme: ThemePreset::CatppuccinMocha,
    }
}

fn init_repo(dir: &Path, remote_url: Option<&str>) -> PathBuf {
    let repo = dir.join("vmux");
    std::fs::create_dir_all(&repo).unwrap();
    for args in [
        &["init", "-b", "main"][..],
        &["config", "user.name", "Test User"][..],
        &["config", "user.email", "test@example.com"][..],
    ] {
        let output = Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{:?}", output);
    }
    std::fs::write(repo.join("README.md"), "fixture\n").unwrap();
    for args in [&["add", "README.md"][..], &["commit", "-m", "init"][..]] {
        let output = Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{:?}", output);
    }
    if let Some(url) = remote_url {
        let output = Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args(["remote", "add", "origin", url])
            .output()
            .unwrap();
        assert!(output.status.success(), "{:?}", output);
    }
    repo.canonicalize().unwrap()
}

fn test_checkout(root: &Path) -> Checkout {
    Checkout {
        root: root.to_path_buf(),
        target: root.join("target"),
        build_target: None,
    }
}

fn test_env(home: &Path) -> Environment {
    let mut env = Environment::current();
    env.set("HOME", home.as_os_str());
    env
}

#[test]
fn parses_owner_and_repo_from_https_ssh_and_scp_remotes() {
    assert_eq!(
        SetupWorktree::parse_remote_slug("https://github.com/vmux-ai/vmux.git"),
        Some(("vmux-ai".into(), "vmux".into()))
    );
    assert_eq!(
        SetupWorktree::parse_remote_slug("https://github.com/alice/my-vmux/"),
        Some(("alice".into(), "my-vmux".into()))
    );
    assert_eq!(
        SetupWorktree::parse_remote_slug("git@github.com:vmux-ai/vmux.git"),
        Some(("vmux-ai".into(), "vmux".into()))
    );
    assert_eq!(
        SetupWorktree::parse_remote_slug("ssh://git@github.com/org/repo.git"),
        Some(("org".into(), "repo".into()))
    );
    assert_eq!(SetupWorktree::parse_remote_slug("/tmp/local-repo"), None);
}

#[test]
fn computes_managed_worktree_path_and_validates_branch_names() {
    let home = Path::new("/Users/dev");
    assert_eq!(
        SetupWorktree::worktree_path(home, "vmux-ai", "vmux", "my-vmux"),
        PathBuf::from("/Users/dev/.vmux/worktrees/vmux-ai/vmux/my-vmux")
    );
    assert_eq!(
        SetupWorktree::worktree_path(home, "vmux-ai", "vmux", "feat/setup"),
        PathBuf::from("/Users/dev/.vmux/worktrees/vmux-ai/vmux/feat-setup")
    );
    assert_eq!(
        SetupWorktree::validate_branch_name("my-vmux"),
        Ok("my-vmux".into())
    );
    assert!(SetupWorktree::validate_branch_name("").is_err());
    assert!(SetupWorktree::validate_branch_name("../escape").is_err());
    assert!(SetupWorktree::validate_branch_name("-leading").is_err());
    assert!(SetupWorktree::validate_branch_name("with space").is_err());
}

#[test]
fn interactive_setup_creates_default_worktree_under_managed_home_root() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let repo = init_repo(dir.path(), Some("https://github.com/vmux-ai/vmux.git"));
    let checkout = test_checkout(&repo);
    let env = test_env(&home);
    let mut input = Cursor::new(b"\n\n".as_slice());
    let mut output = Vec::new();
    let outcome =
        SetupPrompt::run_with_io(&checkout, &env, None, test_mode(), &mut input, &mut output)
            .unwrap();
    let expected = home
        .canonicalize()
        .unwrap()
        .join(".vmux/worktrees/vmux-ai/vmux/my-vmux");
    assert!(outcome.interactive);
    assert!(outcome.created_worktree);
    assert!(outcome.switched_worktree);
    assert_eq!(outcome.branch.as_deref(), Some("my-vmux"));
    assert_eq!(outcome.worktree, expected);
    assert!(expected.join(".git").is_file());
}

#[test]
fn interactive_setup_allows_skipping_worktree_creation_and_reprompts_invalid_names() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let repo = init_repo(dir.path(), Some("git@github.com:alice/vmux.git"));
    let checkout = test_checkout(&repo);
    let env = test_env(&home);

    let mut skip_input = Cursor::new(b"n\n".as_slice());
    let mut skip_output = Vec::new();
    let skipped = SetupPrompt::run_with_io(
        &checkout,
        &env,
        None,
        test_mode(),
        &mut skip_input,
        &mut skip_output,
    )
    .unwrap();
    assert!(!skipped.created_worktree);
    assert!(!skipped.switched_worktree);
    assert_eq!(skipped.worktree, repo);

    let mut custom_input = Cursor::new(b"y\n../bad\nfeat-demo\n".as_slice());
    let mut custom_output = Vec::new();
    let created = SetupPrompt::run_with_io(
        &checkout,
        &env,
        None,
        test_mode(),
        &mut custom_input,
        &mut custom_output,
    )
    .unwrap();
    let expected = home
        .canonicalize()
        .unwrap()
        .join(".vmux/worktrees/alice/vmux/feat-demo");
    assert!(created.created_worktree);
    assert_eq!(created.branch.as_deref(), Some("feat-demo"));
    assert_eq!(created.worktree, expected);
    assert!(
        String::from_utf8(custom_output)
            .unwrap()
            .contains("Invalid branch name")
    );
}

#[test]
fn interactive_setup_reuses_existing_worktree_and_continues_inside_linked_worktree() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let repo = init_repo(dir.path(), Some("https://github.com/vmux-ai/vmux.git"));
    let env = test_env(&home);
    let primary_checkout = test_checkout(&repo);

    let mut create_input = Cursor::new(b"y\nexisting-branch\n".as_slice());
    let mut create_output = Vec::new();
    let first = SetupPrompt::run_with_io(
        &primary_checkout,
        &env,
        None,
        test_mode(),
        &mut create_input,
        &mut create_output,
    )
    .unwrap();
    assert!(first.created_worktree);

    let mut reuse_input = Cursor::new(b"y\nexisting-branch\n".as_slice());
    let mut reuse_output = Vec::new();
    let reused = SetupPrompt::run_with_io(
        &primary_checkout,
        &env,
        None,
        test_mode(),
        &mut reuse_input,
        &mut reuse_output,
    )
    .unwrap();
    assert!(!reused.created_worktree);
    assert!(reused.switched_worktree);
    assert_eq!(reused.worktree, first.worktree);

    let linked_checkout = test_checkout(&first.worktree);
    let mut stay_input = Cursor::new(b"\n".as_slice());
    let mut stay_output = Vec::new();
    let stayed = SetupPrompt::run_with_io(
        &linked_checkout,
        &env,
        None,
        test_mode(),
        &mut stay_input,
        &mut stay_output,
    )
    .unwrap();
    assert!(!stayed.created_worktree);
    assert!(!stayed.switched_worktree);
    assert_eq!(stayed.worktree, first.worktree);
    assert_eq!(stayed.branch.as_deref(), Some("existing-branch"));

    let mut eof_input = Cursor::new(b"".as_slice());
    let mut eof_output = Vec::new();
    assert!(
        SetupPrompt::run_with_io(
            &primary_checkout,
            &env,
            None,
            test_mode(),
            &mut eof_input,
            &mut eof_output,
        )
        .is_err()
    );
}

#[test]
fn health_summary_reports_checks_and_next_commands_and_fails_on_missing_required_tools() {
    let worktree = Path::new("/Users/dev/.vmux/worktrees/vmux-ai/vmux/my-vmux");
    let checks = vec![
        ("cargo".into(), Ok("cargo 1.90.0".into())),
        ("rustup".into(), Ok("rustup 1.28.0".into())),
        ("dx".into(), Err("missing".into())),
        ("cargo-packager".into(), Ok("cargo-packager 0.11.9".into())),
        (
            "bevy_cef_bundle_app".into(),
            Ok("bevy_cef_bundle_app 0.8.1".into()),
        ),
        ("CEF".into(), Ok("verified".into())),
    ];
    let mut output = Vec::new();
    SetupPrompt::render_health_summary(
        "desktop",
        "dev",
        worktree,
        Some("my-vmux"),
        true,
        &checks,
        true,
        &mut output,
    )
    .unwrap();
    let rendered = String::from_utf8(output).unwrap();
    assert!(rendered.contains("[ok] cargo: cargo 1.90.0"));
    assert!(rendered.contains("[optional] dx:"));
    assert!(rendered.contains("[ok] pre-push hook: installed"));
    assert!(rendered.contains(
        "cd /Users/dev/.vmux/worktrees/vmux-ai/vmux/my-vmux && vmux build my-vmux && vmux desktop my-vmux"
    ));

    let missing_checks = vec![
        ("cargo".into(), Ok("cargo 1.90.0".into())),
        ("rustup".into(), Err("missing".into())),
    ];
    let mut failed_output = Vec::new();
    assert!(
        SetupPrompt::render_health_summary(
            "desktop",
            "dev",
            worktree,
            Some("my-vmux"),
            false,
            &missing_checks,
            true,
            &mut failed_output,
        )
        .is_err()
    );
    assert!(
        String::from_utf8(failed_output)
            .unwrap()
            .contains("[missing] rustup: missing")
    );
}
