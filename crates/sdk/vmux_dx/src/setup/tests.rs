use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, Cursor, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};
use vmux_ecs::time::TimePlugin;

use bevy_app::App;
use bevy_ecs::prelude::{ChildOf, Name, With};
use vmux_ecs::cli::{CliInvocation, CliOutcome};
use vmux_ecs::{OperationBundle, OperationState};

use super::SetupOnboarding;
use super::prompt::{HealthSummary, OnboardingPrompt};
use super::worktree::{BranchName, ManagedWorktree, RemoteSlug};
use crate::environment::Environment;
use crate::policy::Policy;
use crate::repository::Checkout;
use crate::steps::{SetupHealthStep, SetupHooksStep};
use crate::storage::Storage;
use crate::tui_render::TerminalMode;
use crate::tui_theme::ThemePreset;
use crate::{Accepted, Attempt, DxPlugin, Settings};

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
    fs::create_dir_all(&repo).unwrap();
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
    fs::write(repo.join("README.md"), "fixture\n").unwrap();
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

fn test_env(home: &Path) -> Environment {
    let mut env = Environment::default();
    env.values
        .insert(("HOME").into(), (home.as_os_str()).into());
    env
}

#[test]
fn parses_owner_and_repo_from_https_ssh_and_scp_remotes() {
    let parse = |url| {
        RemoteSlug::try_from(url)
            .ok()
            .map(|slug| (slug.owner, slug.repo))
    };
    assert_eq!(
        parse("https://github.com/vmux-ai/vmux.git"),
        Some(("vmux-ai".into(), "vmux".into()))
    );
    assert_eq!(
        parse("https://github.com/alice/my-vmux/"),
        Some(("alice".into(), "my-vmux".into()))
    );
    assert_eq!(
        parse("git@github.com:vmux-ai/vmux.git"),
        Some(("vmux-ai".into(), "vmux".into()))
    );
    assert_eq!(
        parse("ssh://git@github.com/org/repo.git"),
        Some(("org".into(), "repo".into()))
    );
    assert_eq!(parse("/tmp/local-repo"), None);
}

#[test]
fn computes_managed_worktree_path_and_validates_branch_names() {
    let home = Path::new("/Users/dev");
    assert_eq!(
        PathBuf::from(ManagedWorktree {
            home,
            owner: "vmux-ai",
            repo: "vmux",
            branch: "my-vmux",
        }),
        PathBuf::from("/Users/dev/.vmux/worktrees/vmux-ai/vmux/my-vmux")
    );
    assert_eq!(
        PathBuf::from(ManagedWorktree {
            home,
            owner: "vmux-ai",
            repo: "vmux",
            branch: "feat/setup",
        }),
        PathBuf::from("/Users/dev/.vmux/worktrees/vmux-ai/vmux/feat-setup")
    );
    assert_eq!(
        BranchName::try_from("my-vmux").map(|b| b.0),
        Ok("my-vmux".into())
    );
    assert!(BranchName::try_from("").is_err());
    assert!(BranchName::try_from("../escape").is_err());
    assert!(BranchName::try_from("-leading").is_err());
    assert!(BranchName::try_from("with space").is_err());
}

#[test]
fn interactive_setup_creates_default_worktree_under_managed_home_root() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    fs::create_dir_all(&home).unwrap();
    let repo = init_repo(dir.path(), Some("https://github.com/vmux-ai/vmux.git"));
    let env = test_env(&home);
    let mut input = Cursor::new(b"\n\n".as_slice());
    let mut output = Vec::new();
    let outcome = SetupOnboarding::try_from((
        &OnboardingPrompt {
            root: &repo,
            env: &env,
            requested_branch: None,
            mode: test_mode(),
        },
        &mut input as &mut dyn BufRead,
        &mut output as &mut dyn Write,
    ))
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
    fs::create_dir_all(&home).unwrap();
    let repo = init_repo(dir.path(), Some("git@github.com:alice/vmux.git"));
    let env = test_env(&home);

    let mut skip_input = Cursor::new(b"n\n".as_slice());
    let mut skip_output = Vec::new();
    let skipped = SetupOnboarding::try_from((
        &OnboardingPrompt {
            root: &repo,
            env: &env,
            requested_branch: None,
            mode: test_mode(),
        },
        &mut skip_input as &mut dyn BufRead,
        &mut skip_output as &mut dyn Write,
    ))
    .unwrap();
    assert!(!skipped.created_worktree);
    assert!(!skipped.switched_worktree);
    assert_eq!(skipped.worktree, repo);

    let mut custom_input = Cursor::new(b"y\n../bad\nfeat-demo\n".as_slice());
    let mut custom_output = Vec::new();
    let created = SetupOnboarding::try_from((
        &OnboardingPrompt {
            root: &repo,
            env: &env,
            requested_branch: None,
            mode: test_mode(),
        },
        &mut custom_input as &mut dyn BufRead,
        &mut custom_output as &mut dyn Write,
    ))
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
    fs::create_dir_all(&home).unwrap();
    let repo = init_repo(dir.path(), Some("https://github.com/vmux-ai/vmux.git"));
    let env = test_env(&home);

    let mut create_input = Cursor::new(b"y\nexisting-branch\n".as_slice());
    let mut create_output = Vec::new();
    let first = SetupOnboarding::try_from((
        &OnboardingPrompt {
            root: &repo,
            env: &env,
            requested_branch: None,
            mode: test_mode(),
        },
        &mut create_input as &mut dyn BufRead,
        &mut create_output as &mut dyn Write,
    ))
    .unwrap();
    assert!(first.created_worktree);

    let mut reuse_input = Cursor::new(b"y\nexisting-branch\n".as_slice());
    let mut reuse_output = Vec::new();
    let reused = SetupOnboarding::try_from((
        &OnboardingPrompt {
            root: &repo,
            env: &env,
            requested_branch: None,
            mode: test_mode(),
        },
        &mut reuse_input as &mut dyn BufRead,
        &mut reuse_output as &mut dyn Write,
    ))
    .unwrap();
    assert!(!reused.created_worktree);
    assert!(reused.switched_worktree);
    assert_eq!(reused.worktree, first.worktree);

    let mut stay_input = Cursor::new(b"\n".as_slice());
    let mut stay_output = Vec::new();
    let stayed = SetupOnboarding::try_from((
        &OnboardingPrompt {
            root: &first.worktree,
            env: &env,
            requested_branch: None,
            mode: test_mode(),
        },
        &mut stay_input as &mut dyn BufRead,
        &mut stay_output as &mut dyn Write,
    ))
    .unwrap();
    assert!(!stayed.created_worktree);
    assert!(!stayed.switched_worktree);
    assert_eq!(stayed.worktree, first.worktree);
    assert_eq!(stayed.branch.as_deref(), Some("existing-branch"));

    let mut eof_input = Cursor::new(b"".as_slice());
    let mut eof_output = Vec::new();
    assert!(
        SetupOnboarding::try_from((
            &OnboardingPrompt {
                root: &repo,
                env: &env,
                requested_branch: None,
                mode: test_mode(),
            },
            &mut eof_input as &mut dyn BufRead,
            &mut eof_output as &mut dyn Write,
        ))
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
    <()>::try_from(HealthSummary {
        platform: "desktop",
        profile: "dev",
        worktree,
        branch: Some("my-vmux"),
        switched: true,
        checks: &checks,
        hook_installed: true,
        output: &mut output,
    })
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
        <()>::try_from(HealthSummary {
            platform: "desktop",
            profile: "dev",
            worktree,
            branch: Some("my-vmux"),
            switched: false,
            checks: &missing_checks,
            hook_installed: true,
            output: &mut failed_output,
        })
        .is_err()
    );
    assert!(
        String::from_utf8(failed_output)
            .unwrap()
            .contains("[missing] rustup: missing")
    );
}

#[test]
fn setup_plan_schedules_hooks_and_health_only_for_interactive_onboarding() {
    for interactive in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let checkout = Checkout {
            root: root.clone(),
            target: root.join("target"),
            build_target: None,
        };
        let mut app = App::new();
        app.add_plugins((
            TimePlugin,
            vmux_ecs::OperationPlugin,
            vmux_job::JobsPlugin,
            vmux_manifest::RegistryPlugin,
            DxPlugin,
        ));
        let op = app
            .world_mut()
            .spawn((
                Accepted,
                CliInvocation {
                    command: "dx.setup".into(),
                    arguments: BTreeMap::from([
                        ("build-profile".into(), vec!["dev".into()]),
                        ("platform".into(), vec!["web".into()]),
                    ]),
                },
                SetupOnboarding {
                    interactive,
                    worktree: root.clone(),
                    branch: Some("my-vmux".into()),
                    created_worktree: interactive,
                    switched_worktree: interactive,
                },
                OperationBundle::try_new("dx.setup").unwrap().running(),
                Name::new("dx.setup"),
                checkout,
                Settings(Environment::default()),
                Storage::from(Policy::environment().unwrap()),
            ))
            .id();
        app.update();
        let mut hooks_count = 0usize;
        let mut health_count = 0usize;
        let mut hooks_query = app
            .world_mut()
            .query_filtered::<&ChildOf, With<SetupHooksStep>>();
        for parent in hooks_query.iter(app.world()) {
            if parent.parent() == op {
                hooks_count += 1;
            }
        }
        let mut health_query = app
            .world_mut()
            .query_filtered::<&ChildOf, With<SetupHealthStep>>();
        for parent in health_query.iter(app.world()) {
            if parent.parent() == op {
                health_count += 1;
            }
        }
        assert_eq!(hooks_count, usize::from(interactive));
        assert_eq!(health_count, usize::from(interactive));
    }
}

#[test]
fn setup_hooks_step_installs_executable_pre_push_hook() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let git = Command::new("git")
        .arg("-C")
        .arg(&root)
        .args(["init", "-b", "main"])
        .output()
        .unwrap();
    assert!(git.status.success());
    let checkout = Checkout {
        root: root.clone(),
        target: root.join("target"),
        build_target: None,
    };
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::OperationPlugin,
        vmux_job::JobsPlugin,
        vmux_manifest::RegistryPlugin,
        DxPlugin,
    ));
    let op = app
        .world_mut()
        .spawn((
            Accepted,
            OperationBundle::try_new("dx.setup").unwrap().running(),
            Name::new("dx.setup"),
            checkout,
            Settings(Environment::default()),
            Storage::from(Policy::environment().unwrap()),
        ))
        .id();
    app.world_mut().spawn((
        Name::new("Install Git pre-push hook"),
        SetupHooksStep,
        OperationState::Pending,
        ChildOf(op),
        Attempt(1),
    ));
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        app.update();
        if let Some(CliOutcome(Ok(code))) = app.world().get::<CliOutcome>(op) {
            assert_eq!(*code, 0);
            break;
        }
        assert!(Instant::now() < deadline, "setup hooks step did not finish");
        thread::park_timeout(Duration::from_millis(10));
    }
    let hook = root.join(".git/hooks/pre-push");
    assert!(hook.is_file());
    let contents = fs::read_to_string(&hook).unwrap();
    assert!(contents.contains("scripts/hooks/pre-push"));
}
