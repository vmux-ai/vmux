use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use bevy_app::App;
use bevy_ecs::prelude::Name;
use vmux_ecs::cli::{CliInvocation, CliOutcome};

use super::{
    DirtyState, MergeStatus, WorktreeCleanJsonReport, WorktreeHome, WorktreeJsonEntry,
    WorktreePlugin, WorktreeReportOutput,
};

fn git(dir: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "Vmux Test")
        .env("GIT_AUTHOR_EMAIL", "test@vmux.ai")
        .env("GIT_COMMITTER_NAME", "Vmux Test")
        .env("GIT_COMMITTER_EMAIL", "test@vmux.ai")
        .output()
        .expect("git command should spawn");
    assert!(
        output.status.success(),
        "git {:?} in {} failed: {}",
        args,
        dir.display(),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn init_repo_with_remote(base: &Path) -> (PathBuf, PathBuf) {
    let remote = base.join("origin.git");
    let primary = base.join("primary");
    std::fs::create_dir_all(&remote).unwrap();
    std::fs::create_dir_all(&primary).unwrap();
    git(&remote, &["init", "--bare", "-b", "main"]);
    git(&primary, &["init", "-b", "main"]);
    git(
        &primary,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    std::fs::write(primary.join("README.md"), "hello\n").unwrap();
    git(&primary, &["add", "README.md"]);
    git(&primary, &["commit", "-m", "initial"]);
    git(&primary, &["push", "-u", "origin", "main"]);
    (
        remote.canonicalize().unwrap(),
        primary.canonicalize().unwrap(),
    )
}

fn run_wt_command(
    home: &Path,
    command: &str,
    arguments: BTreeMap<String, Vec<std::ffi::OsString>>,
) -> (Result<u8, String>, Option<String>) {
    let mut app = App::new();
    app.world_mut()
        .spawn((Name::new("Worktree home"), WorktreeHome(home.to_path_buf())));
    app.add_plugins(WorktreePlugin);
    let entity = app
        .world_mut()
        .spawn(CliInvocation {
            command: command.into(),
            arguments,
        })
        .id();
    app.update();
    let result = app
        .world()
        .get::<CliOutcome>(entity)
        .expect("CliOutcome must be populated")
        .0
        .clone();
    let output = app
        .world()
        .get::<WorktreeReportOutput>(entity)
        .map(|out| out.0.clone());
    (result, output)
}

#[test]
fn wt_clean_preserves_dirty_and_unmerged_worktrees() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let fake_home = base.join("home");
    std::fs::create_dir_all(&fake_home).unwrap();
    let (_remote, primary) = init_repo_with_remote(&base);

    let (res, out) = run_wt_command(
        &fake_home,
        "dx.wt.new",
        BTreeMap::from([
            ("root".into(), vec![primary.as_os_str().to_os_string()]),
            ("name".into(), vec!["merged-clean".into()]),
            ("branch".into(), vec!["feat/merged-clean".into()]),
            ("json".into(), vec!["true".into()]),
        ]),
    );
    assert_eq!(res, Ok(0));
    let merged_entry: WorktreeJsonEntry = serde_json::from_str(&out.unwrap()).unwrap();
    let merged_path = PathBuf::from(&merged_entry.path);
    assert!(merged_path.is_dir());
    assert!(primary.join(".git/hooks/pre-push").is_file());

    let (dup_res, _) = run_wt_command(
        &fake_home,
        "dx.wt.new",
        BTreeMap::from([
            ("root".into(), vec![primary.as_os_str().to_os_string()]),
            ("name".into(), vec!["merged-clean".into()]),
        ]),
    );
    assert!(dup_res.is_err(), "duplicate path must fail fast");

    let (res, out) = run_wt_command(
        &fake_home,
        "dx.worktree.new",
        BTreeMap::from([
            ("root".into(), vec![primary.as_os_str().to_os_string()]),
            ("name".into(), vec!["merged-dirty".into()]),
            ("branch".into(), vec!["feat/merged-dirty".into()]),
            ("json".into(), vec!["true".into()]),
        ]),
    );
    assert_eq!(res, Ok(0));
    let dirty_entry: WorktreeJsonEntry = serde_json::from_str(&out.unwrap()).unwrap();
    let dirty_path = PathBuf::from(&dirty_entry.path);
    std::fs::write(dirty_path.join("untracked.txt"), "wip\n").unwrap();

    let (res, out) = run_wt_command(
        &fake_home,
        "dx.wt.new",
        BTreeMap::from([
            ("root".into(), vec![primary.as_os_str().to_os_string()]),
            ("name".into(), vec!["unmerged-clean".into()]),
            ("branch".into(), vec!["feat/unmerged-clean".into()]),
            ("json".into(), vec!["true".into()]),
        ]),
    );
    assert_eq!(res, Ok(0));
    let unmerged_entry: WorktreeJsonEntry = serde_json::from_str(&out.unwrap()).unwrap();
    let unmerged_path = PathBuf::from(&unmerged_entry.path);
    std::fs::write(unmerged_path.join("feature.txt"), "unmerged work\n").unwrap();
    git(&unmerged_path, &["add", "feature.txt"]);
    git(&unmerged_path, &["commit", "-m", "unmerged commit"]);

    let (list_res, list_out) = run_wt_command(
        &fake_home,
        "dx.wt.list",
        BTreeMap::from([
            ("root".into(), vec![primary.as_os_str().to_os_string()]),
            ("json".into(), vec!["true".into()]),
        ]),
    );
    assert_eq!(list_res, Ok(0));
    let listed: Vec<WorktreeJsonEntry> = serde_json::from_str(&list_out.unwrap()).unwrap();
    assert_eq!(listed.len(), 4);
    assert!(listed.iter().any(|w| {
        w.branch.as_deref() == Some("feat/merged-clean")
            && w.dirty == DirtyState::Clean
            && w.merge == MergeStatus::Merged
    }));
    assert!(listed.iter().any(|w| {
        w.branch.as_deref() == Some("feat/merged-dirty")
            && w.dirty == DirtyState::Dirty
            && w.merge == MergeStatus::Merged
    }));
    assert!(listed.iter().any(|w| {
        w.branch.as_deref() == Some("feat/unmerged-clean")
            && w.dirty == DirtyState::Clean
            && w.merge == MergeStatus::Unmerged
    }));

    let (dry_res, dry_out) = run_wt_command(
        &fake_home,
        "dx.wt.clean",
        BTreeMap::from([
            ("root".into(), vec![primary.as_os_str().to_os_string()]),
            ("json".into(), vec!["true".into()]),
        ]),
    );
    assert_eq!(dry_res, Ok(0));
    let dry_report: WorktreeCleanJsonReport = serde_json::from_str(&dry_out.unwrap()).unwrap();
    assert!(dry_report.dry_run);
    assert_eq!(dry_report.eligible_count, 1);
    assert_eq!(dry_report.removed_count, 0);
    assert_eq!(dry_report.preserved_count, 3);
    assert!(merged_path.exists(), "dry-run must not remove anything");

    let (apply_res, apply_out) = run_wt_command(
        &fake_home,
        "dx.worktree.clean",
        BTreeMap::from([
            ("root".into(), vec![primary.as_os_str().to_os_string()]),
            ("apply".into(), vec!["true".into()]),
            ("json".into(), vec!["true".into()]),
        ]),
    );
    assert_eq!(apply_res, Ok(0));
    let apply_report: WorktreeCleanJsonReport = serde_json::from_str(&apply_out.unwrap()).unwrap();
    assert!(!apply_report.dry_run);
    assert_eq!(apply_report.eligible_count, 1);
    assert_eq!(apply_report.removed_count, 1);
    assert_eq!(apply_report.preserved_count, 3);

    assert!(
        !merged_path.exists(),
        "clean merged worktree must be removed with --apply"
    );
    assert!(primary.exists(), "primary checkout must be preserved");
    assert!(dirty_path.exists(), "dirty worktree must be preserved");
    assert!(
        unmerged_path.exists(),
        "unmerged worktree must be preserved"
    );
}
