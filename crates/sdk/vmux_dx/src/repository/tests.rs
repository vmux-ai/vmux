use std::fs;

use crate::debug::jobs::Task;
use crate::repository::Read;
use std::process::Command;
use vmux_job::JobRequest;

use super::*;

struct Fixture {
    directory: tempfile::TempDir,
    root: PathBuf,
}

#[cfg(test)]
impl Fixture {
    fn resolve(
        &self,
        path: &Path,
        branch: Option<&OsStr>,
    ) -> std::result::Result<Checkout, String> {
        let mut app = bevy_app::App::new();
        app.add_plugins((
            vmux_ecs::time::TimePlugin,
            vmux_job::JobsPlugin,
            crate::repository_selection::RepositorySelectionPlugin,
        ));
        let entity = app
            .world_mut()
            .spawn(crate::repository_selection::Input {
                path: path.to_owned(),
                branch: branch.map(OsString::from),
                allow_external: false,
            })
            .id();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            app.update();
            if let Some(checkout) = app.world().get::<Checkout>(entity) {
                return Ok(checkout.clone());
            }
            if app
                .world()
                .get::<vmux_ecs::cli::CliResult>(entity)
                .is_some()
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "repository selection did not complete"
            );
            std::thread::park_timeout(std::time::Duration::from_millis(10));
        }
        Err(app
            .world()
            .get::<vmux_ecs::cli::CliResult>(entity)
            .unwrap()
            .0
            .as_ref()
            .unwrap_err()
            .clone())
    }

    fn cloud() -> Self {
        let fixture = Self::new();
        fs::remove_dir_all(fixture.root.join("crates")).unwrap();
        let _ = fs::remove_file(fixture.root.join("vmux.toml"));
        fs::write(fixture.root.join(".gitmodules"), "").unwrap();
        fs::write(
            fixture.root.join("Cargo.toml"),
            "[workspace]\nmembers = []\n",
        )
        .unwrap();
        fixture.git(&["add", "-A"]);
        fixture.git(&[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            "Cloud fixture",
        ]);
        fixture
    }

    fn client(&self, cloud: &Path, branch: &str) -> PathBuf {
        let client = cloud.join("client");
        fs::create_dir_all(client.join("crates/app/vmux_cli")).unwrap();
        fs::write(
            client.join("vmux.toml"),
            "[project]\nname = \"fixture\"\nkind = \"workspace\"\n",
        )
        .unwrap();
        fs::write(
            client.join("crates/app/vmux_cli/Cargo.toml"),
            "[package]\nname = \"vmux_cli\"\n",
        )
        .unwrap();
        for arguments in [
            vec!["init", "-b", branch],
            vec!["add", "."],
            vec![
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-m",
                "Client fixture",
            ],
        ] {
            let output = Command::new("git")
                .arg("-C")
                .arg(&client)
                .args(arguments)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        client.canonicalize().unwrap()
    }
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("repository");
        fs::create_dir_all(root.join("crates/app/vmux_cli")).unwrap();
        fs::write(
            root.join("vmux.toml"),
            "[project]\nname = \"fixture\"\nkind = \"workspace\"\n",
        )
        .unwrap();
        fs::write(
            root.join("crates/app/vmux_cli/Cargo.toml"),
            "[package]\nname = \"vmux_cli\"\n",
        )
        .unwrap();
        let fixture = Self { directory, root };
        fixture.git(&["init", "-b", "main"]);
        fixture.git(&["add", "."]);
        fixture.git(&[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            "Fixture",
        ]);
        fixture
    }

    fn git(&self, args: &[&str]) {
        let output = Command::new("git")
            .arg("-C")
            .arg(&self.root)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn worktree(&self, branch: &str, relative: &str) -> PathBuf {
        let path = self.directory.path().join(relative);
        self.git(&["worktree", "add", "-b", branch, path.to_str().unwrap()]);
        path.canonicalize().unwrap()
    }
}

#[test]
fn removing_the_request_cancels_its_git_process_without_blocking_the_schedule() {
    let fixture = Fixture::new();
    let mut app = bevy_app::App::new();
    app.add_plugins((
        vmux_ecs::time::TimePlugin,
        vmux_job::JobsPlugin,
        crate::repository_selection::RepositorySelectionPlugin,
    ));
    let request = app
        .world_mut()
        .spawn(crate::repository_selection::Input {
            path: fixture.root.clone(),
            branch: Some("main".into()),
            allow_external: false,
        })
        .id();
    app.update();
    let job = app
        .world_mut()
        .query_filtered::<Entity, With<Read>>()
        .single(app.world())
        .unwrap();
    let read = Read {
        root: fixture.root.clone(),
        arguments: vec![
            "-c",
            "alias.wait=!echo $$ > read-started.pending; mv read-started.pending read-started; sleep 2",
            "wait",
        ],
    };
    let (task, flight) = Task::new(
        read.clone(),
        None,
        Vec::new(),
        app.world().resource::<vmux_ecs::JobWake>().0.clone(),
    );
    app.world_mut()
        .entity_mut(job)
        .insert((read, flight, JobRequest(task)));
    app.update();
    let started = fixture.root.join("read-started");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while !started.exists() {
        assert!(
            std::time::Instant::now() < deadline,
            "Git read never started"
        );
        std::thread::park_timeout(std::time::Duration::from_millis(10));
    }
    let process: i32 = fs::read_to_string(started).unwrap().trim().parse().unwrap();
    let update = std::time::Instant::now();
    app.update();
    assert!(
        update.elapsed() < std::time::Duration::from_millis(250),
        "Git read blocked the ECS schedule"
    );
    app.world_mut().despawn(request);
    app.update();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1);
    while unsafe { libc::kill(process, 0) } == 0 {
        assert!(
            std::time::Instant::now() < deadline,
            "Git process survived its owner removal"
        );
        std::thread::park_timeout(std::time::Duration::from_millis(10));
    }
    assert!(app.world().get_entity(job).is_err());
}

#[test]
fn submodule_primary_checkout_is_resolved_from_its_git_directory() {
    let fixture = Fixture::cloud();
    let source = fixture.client(&fixture.directory.path().join("source"), "client-primary");
    fixture.git(&[
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "add",
        source.to_str().unwrap(),
        "client",
    ]);
    assert_eq!(
        fixture
            .resolve(&fixture.root, Some(OsStr::new("client-primary")))
            .unwrap()
            .root,
        fixture.root.join("client").canonicalize().unwrap()
    );
}

#[test]
fn cloud_selection_discovers_client_branches_in_other_cloud_worktrees() {
    let fixture = Fixture::cloud();
    fixture.client(&fixture.root, "client-main");
    let cloud = fixture.worktree("cloud-topic", "different-cloud-directory");
    let client = fixture.client(&cloud, "client-topic");
    assert_eq!(
        fixture
            .resolve(&fixture.root, Some(OsStr::new("client-topic")))
            .unwrap()
            .root,
        client
    );
    let standalone = client.join(".worktrees/standalone-directory");
    let output = Command::new("git")
        .arg("-C")
        .arg(&client)
        .args(["worktree", "add", "-b", "client-standalone"])
        .arg(&standalone)
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        fixture
            .resolve(&fixture.root, Some(OsStr::new("client-standalone")))
            .unwrap()
            .root,
        standalone.canonicalize().unwrap()
    );
}

#[test]
fn cloud_branch_precedes_client_branch_and_client_branch_precedes_directory_alias() {
    let fixture = Fixture::cloud();
    let client = fixture.client(&fixture.root, "navigation");
    fixture.worktree("other", "navigation");
    assert_eq!(
        fixture
            .resolve(&fixture.root, Some(OsStr::new("navigation")))
            .unwrap()
            .root,
        client
    );
    let selected = fixture.worktree("navigation", "cloud-priority");
    let selected_client = fixture.client(&selected, "unrelated-client-name");
    assert_eq!(
        fixture
            .resolve(&fixture.root, Some(OsStr::new("navigation")))
            .unwrap()
            .root,
        selected_client
    );
}

#[test]
fn standalone_cloud_discovers_sibling_client_and_its_external_worktrees() {
    let fixture = Fixture::new();
    fs::remove_dir_all(fixture.root.join("crates")).unwrap();
    let _ = fs::remove_file(fixture.root.join("vmux.toml"));
    fs::create_dir_all(fixture.root.join("dx")).unwrap();
    fs::write(fixture.root.join("dx/feature.ron"), "(cli: None)\n").unwrap();
    fs::write(
        fixture.root.join("Cargo.toml"),
        "[workspace]\nmembers = []\n",
    )
    .unwrap();
    fixture.git(&["add", "-A"]);
    fixture.git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "-m",
        "Standalone cloud fixture",
    ]);
    let sibling = fixture.root.parent().unwrap().join("vmux");
    fs::create_dir_all(sibling.join("crates/app/vmux_cli")).unwrap();
    fs::write(
        sibling.join("vmux.toml"),
        "[project]\nname = \"fixture\"\nkind = \"workspace\"\n",
    )
    .unwrap();
    fs::write(
        sibling.join("crates/app/vmux_cli/Cargo.toml"),
        "[package]\nname = \"vmux_cli\"\n",
    )
    .unwrap();
    for arguments in [
        vec!["init", "-b", "main"],
        vec!["add", "."],
        vec![
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            "Standalone vmux fixture",
        ],
    ] {
        let output = Command::new("git")
            .arg("-C")
            .arg(&sibling)
            .args(arguments)
            .output()
            .unwrap();
        assert!(output.status.success());
    }
    let external = fixture
        .directory
        .path()
        .join("managed-worktrees/vmux-ai/vmux/feature-topic");
    let output = Command::new("git")
        .arg("-C")
        .arg(&sibling)
        .args(["worktree", "add", "-b", "feature-topic"])
        .arg(&external)
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        fixture.resolve(&fixture.root, None).unwrap().root,
        sibling.canonicalize().unwrap()
    );
    assert_eq!(
        fixture
            .resolve(&fixture.root, Some(OsStr::new("feature-topic")))
            .unwrap()
            .root,
        external.canonicalize().unwrap()
    );
}

#[test]
fn ambiguous_client_branches_across_cloud_worktrees_are_refused() {
    let fixture = Fixture::cloud();
    fixture.client(&fixture.root, "client-main");
    for (branch, directory) in [("first", "first-cloud"), ("second", "second-cloud")] {
        let cloud = fixture.worktree(branch, directory);
        fixture.client(&cloud, "shared-client-branch");
    }
    assert!(
        fixture
            .resolve(&fixture.root, Some(OsStr::new("shared-client-branch")))
            .unwrap_err()
            .to_string()
            .contains("multiple")
    );
}

#[test]
fn build_titles_follow_the_selected_branch_and_detached_revision() {
    let fixture = Fixture::new();
    let worktree = fixture.worktree("fixture/topic", "different-directory");
    let checkout = fixture.resolve(&worktree, None).unwrap();
    assert_eq!(
        crate::repository::CheckoutTitle::try_from((&checkout, "dev", "Vmux"))
            .map(|title| title.0)
            .unwrap(),
        "Vmux Dev (fixture/topic)"
    );
    assert_eq!(
        crate::repository::CheckoutTitle::try_from((&checkout, "local", "Vmux"))
            .map(|title| title.0)
            .unwrap(),
        "Vmux (fixture/topic)"
    );
    assert_eq!(
        crate::repository::CheckoutTitle::try_from((&checkout, "release", "Vmux"))
            .map(|title| title.0)
            .unwrap(),
        "Vmux"
    );
    let status = Command::new("git")
        .arg("-C")
        .arg(&worktree)
        .args(["branch", "-m", "fixture/renamed"])
        .status()
        .unwrap();
    assert!(status.success());
    assert_eq!(
        crate::repository::CheckoutTitle::try_from((&checkout, "dev", "Vmux"))
            .map(|title| title.0)
            .unwrap(),
        "Vmux Dev (fixture/renamed)"
    );
    let status = Command::new("git")
        .arg("-C")
        .arg(&worktree)
        .args(["checkout", "--detach"])
        .output()
        .unwrap()
        .status;
    assert!(status.success());
    let revision = Command::new("git")
        .arg("-C")
        .arg(&worktree)
        .args(["rev-parse", "--short=7", "HEAD"])
        .output()
        .unwrap();
    assert!(revision.status.success());
    assert_eq!(
        crate::repository::CheckoutTitle::try_from((&checkout, "local", "Vmux"))
            .map(|title| title.0)
            .unwrap(),
        format!(
            "Vmux ({})",
            std::str::from_utf8(&revision.stdout).unwrap().trim()
        )
    );
}

#[test]
fn branch_name_resolves_a_differently_named_worktree_and_directory_alias_remains_available() {
    let fixture = Fixture::new();
    let worktree = fixture.worktree("topic/navigation", "checkout-with-another-name");
    assert_eq!(
        fixture
            .resolve(&fixture.root, Some(OsStr::new("topic/navigation")))
            .unwrap()
            .root,
        worktree
    );
    assert_eq!(
        fixture
            .resolve(
                &fixture.root,
                Some(OsStr::new("checkout-with-another-name"))
            )
            .unwrap()
            .root,
        worktree
    );
    let head = Command::new("git")
        .arg("-C")
        .arg(&fixture.root)
        .args(["branch", "--show-current"])
        .output()
        .unwrap();
    assert_eq!(std::str::from_utf8(&head.stdout).unwrap().trim(), "main");
}

#[test]
fn exact_branch_precedes_an_alias_and_ambiguous_directory_names_are_refused() {
    let fixture = Fixture::new();
    fixture.worktree("other", "navigation");
    let branch = fixture.worktree("navigation", "different-directory");
    assert_eq!(
        fixture
            .resolve(&fixture.root, Some(OsStr::new("navigation")))
            .unwrap()
            .root,
        branch
    );
    fixture.worktree("first", "one/shared");
    fixture.worktree("second", "two/shared");
    assert!(
        fixture
            .resolve(&fixture.root, Some(OsStr::new("shared")))
            .unwrap_err()
            .to_string()
            .contains("ambiguous")
    );
}

#[test]
fn an_unchecked_out_branch_is_refused_and_no_selector_uses_the_current_checkout() {
    let fixture = Fixture::new();
    fixture.git(&["branch", "idle"]);
    assert!(
        fixture
            .resolve(&fixture.root, Some(OsStr::new("idle")))
            .is_err()
    );
    assert_eq!(
        fixture.resolve(&fixture.root, None).unwrap().root,
        fixture.root.canonicalize().unwrap()
    );
}

#[test]
fn linked_worktree_shares_primary_tools_root_except_in_ci() {
    let fixture = Fixture::new();
    let primary = fixture.root.canonicalize().unwrap();
    let worktree = fixture.worktree("feature-tools", "linked-tools");
    let checkout = Checkout {
        root: worktree.clone(),
        target: worktree.join("target"),
        build_target: None,
    };
    let mut local = crate::environment::Environment::current();
    local.remove("CI");
    assert_eq!(
        crate::repository::CheckoutToolsRoot::from((&checkout, &local)).0,
        primary
    );
    local.set("CI", "true");
    assert_eq!(
        crate::repository::CheckoutToolsRoot::from((&checkout, &local)).0,
        worktree
    );
}
