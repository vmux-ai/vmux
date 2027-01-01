use std::fs;
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use bevy_app::App;
use bevy_ecs::message::MessageReader;
use bevy_ecs::prelude::*;
use vmux_ecs::time::TimePlugin;
use vmux_git::event::DiffKind;
use vmux_git::worktree::{CheckoutInfo, RepoInfo};
use vmux_git::{
    DiffLines, GitPlugin, RepoInfoCache, Repository, RepositoryDiff, RepositoryProvisionCompleted,
    RepositoryProvisionOperation, RepositoryProvisionRequest,
};

#[derive(Resource, Default)]
struct ProvisionOutcomes(Vec<RepositoryProvisionCompleted>);

fn collect_outcomes(
    mut reader: MessageReader<RepositoryProvisionCompleted>,
    mut outcomes: ResMut<ProvisionOutcomes>,
) {
    for event in reader.read() {
        outcomes.0.push(event.clone());
    }
}

fn run_git(dir: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.com")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.com")
        .status()
        .expect("git command should execute");
    assert!(status.success(), "git {args:?} failed");
}

#[test]
fn headless_git_host_provisions_watches_and_diffs_without_ui() {
    let temp = tempfile::tempdir().expect("tempdir");
    let repo_dir = temp.path().join("sample-repo");

    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_job::JobsPlugin,
        GitPlugin,
    ))
    .init_resource::<ProvisionOutcomes>()
    .add_systems(bevy_app::Update, collect_outcomes);
    app.finish();
    app.cleanup();
    app.update();

    let requester = app.world_mut().spawn_empty().id();
    app.world_mut().write_message(RepositoryProvisionRequest {
        requester,
        operation: RepositoryProvisionOperation::Initialize {
            destination: repo_dir.clone(),
            initial_branch: "main".to_string(),
        },
    });

    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        app.update();
        if let Some(outcome) = app
            .world()
            .resource::<ProvisionOutcomes>()
            .0
            .iter()
            .find(|event| event.requester == requester)
        {
            assert_eq!(outcome.result, Ok(()));
            break;
        }
        assert!(Instant::now() < deadline, "repository provision timed out");
        thread::sleep(Duration::from_millis(5));
    }

    let discovered = Repository::try_from(repo_dir.as_path()).expect("discover provisioned repo");
    assert_eq!(
        discovered.0.canonicalize().expect("canonical discovered"),
        repo_dir.canonicalize().expect("canonical target")
    );
    let checkout = CheckoutInfo::try_from(repo_dir.as_path()).expect("checkout info");
    assert_eq!(String::try_from(&checkout).expect("head ref"), "main");

    let file = repo_dir.join("lib.rs");
    fs::write(&file, "pub fn answer() -> u32 { 42 }\n").expect("write file");
    run_git(&repo_dir, &["add", "lib.rs"]);
    run_git(&repo_dir, &["commit", "-qm", "initial"]);

    let commit_lines = DiffLines::try_from((RepositoryDiff(&discovered.0), "HEAD"))
        .expect("commit diff lines")
        .0;
    let added = commit_lines
        .iter()
        .find(|line| line.kind == DiffKind::Add)
        .expect("added diff line");
    let rendered: String = added.spans.iter().map(|span| span.text.as_str()).collect();
    assert_eq!(rendered, "pub fn answer() -> u32 { 42 }");

    let observer = app.world_mut().spawn_empty().id();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        app.update();
        let mut query = app.world_mut().query::<&mut RepoInfoCache>();
        let mut cache = query.single_mut(app.world_mut()).expect("repo info cache");
        if let Ok(info) =
            RepoInfo::try_from((&mut cache.store, observer, repo_dir.as_path(), false))
        {
            assert_eq!(info.branch, "main");
            break;
        }
        assert!(Instant::now() < deadline, "repo info cache load timed out");
        thread::sleep(Duration::from_millis(5));
    }
}
