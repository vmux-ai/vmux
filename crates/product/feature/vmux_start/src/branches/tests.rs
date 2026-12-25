use super::bridge::{
    BranchRead, BranchRequest, BranchSubscriber, RefsComplete, RegistrationsComplete,
};
use super::*;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::time::Duration;
use vmux_api::command_bar::{CommandBarUiState, StartProjectBranches};
use vmux_ecs::{OperationState, PageMetadata, UiEvent};
use vmux_git::GitTask;
use vmux_test::{TestDriver, TestTempDir};

struct Repository {
    _root: TestTempDir,
    path: PathBuf,
}

impl Repository {
    fn new() -> Self {
        Self::with_suffix("")
    }

    fn with_suffix(suffix: &str) -> Self {
        let root = TestTempDir::new("vmux-start-repo").unwrap();
        let path = if suffix.is_empty() {
            root.path().to_path_buf()
        } else {
            root.create_dir(format!("repo{suffix}")).unwrap()
        };
        let repo = Self { _root: root, path };
        repo.run(&["init", "-qb", "main"]);
        repo.run(&["config", "user.name", "Fixture"]);
        repo.run(&["config", "user.email", "fixture@example.test"]);
        repo.run(&[
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--allow-empty",
            "-qm",
            "base",
        ]);
        repo.run(&["branch", "topic"]);
        repo
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn run(&self, args: &[&str]) {
        let output = Command::new("git")
            .arg("-C")
            .arg(self.path())
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[derive(Resource, Default)]
struct Received(Vec<(Entity, StartProjectBranches)>);

impl Received {
    fn record(event: On<vmux_ecs::UiStateWrite<CommandBarUiState>>, mut received: ResMut<Self>) {
        if let Some(branches) = &event.event().update.project_branches {
            received
                .0
                .push((event.event().webview, (**branches).clone()));
        }
    }
}

struct BlockedWorkers {
    releases: Vec<mpsc::Sender<()>>,
    tasks: Vec<GitTask<()>>,
}

impl BlockedWorkers {
    fn new(runtime: &GitRuntime) -> Self {
        let mut releases = Vec::new();
        let mut tasks = Vec::new();
        for _ in 0..2 {
            let (release, resume) = mpsc::channel();
            let (started, ready) = mpsc::channel();
            let task = runtime
                .background
                .try_spawn(None, move || {
                    started.send(()).unwrap();
                    resume.recv_timeout(Duration::from_secs(10)).unwrap();
                })
                .ok()
                .unwrap();
            ready.recv_timeout(Duration::from_secs(2)).unwrap();
            tasks.push(task);
            releases.push(release);
        }
        Self { releases, tasks }
    }
}

impl Drop for BlockedWorkers {
    fn drop(&mut self) {
        for release in &self.releases {
            let _ = release.send(());
        }
        for task in &mut self.tasks {
            task.cancel();
        }
    }
}

struct BranchPages(App, Repository);

impl BranchPages {
    fn new(repository: Repository) -> Self {
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            vmux_ecs::OperationPlugin,
            BranchesPlugin,
        ))
        .init_resource::<Received>()
        .add_observer(Received::record);
        Self(app, repository)
    }

    fn page(&mut self) -> Entity {
        self.0.world_mut().spawn_empty().id()
    }

    fn request(&mut self, owner: Entity, path: &Path, request_id: u64) {
        self.0.world_mut().trigger(UiEvent {
            page: owner,
            payload: StartBranchesRequest {
                project: path.to_string_lossy().into_owned(),
                request_id,
            },
        });
        self.0.world_mut().flush();
    }

    fn wait(&mut self, owner: Entity, request_id: u64) -> StartProjectBranches {
        TestDriver(&mut self.0)
            .drive_until(Duration::from_secs(5), |world| {
                world
                    .resource::<Received>()
                    .0
                    .iter()
                    .any(|(target, output)| *target == owner && output.request_id == request_id)
            })
            .expect("branch request did not complete");
        self.0
            .world()
            .resource::<Received>()
            .0
            .iter()
            .find(|(target, output)| *target == owner && output.request_id == request_id)
            .unwrap()
            .1
            .clone()
    }

    fn blocked(&self) -> BlockedWorkers {
        BlockedWorkers::new(self.0.world().resource::<GitRuntime>())
    }

    fn operation(&mut self, owner: Entity) -> Entity {
        self.0
            .world_mut()
            .query::<(Entity, &BranchRequest)>()
            .iter(self.0.world())
            .find(|(_, request)| request.owner == owner)
            .unwrap()
            .0
    }

    fn swap_metadata_before_publish(&mut self, replacement: &Path) {
        self.0.add_systems(
            Update,
            MetadataSwap::apply
                .after(BranchPhase::Materialize)
                .before(BranchPhase::Publish),
        );
        let directory = self.1.path().canonicalize().unwrap();
        self.0.world_mut().spawn(MetadataSwap {
            target: directory.join(".git"),
            replacement: replacement.join(".git"),
            backup: directory.join("parked-git"),
        });
    }
}

#[derive(Component)]
struct MetadataSwap {
    target: PathBuf,
    replacement: PathBuf,
    backup: PathBuf,
}

impl MetadataSwap {
    fn apply(
        swaps: Query<(Entity, &Self)>,
        completed: Query<
            Entity,
            (
                With<BranchRead>,
                With<RefsComplete>,
                With<RegistrationsComplete>,
            ),
        >,
        requests: Query<(&BranchRequest, &BranchSubscriber)>,
        mut commands: Commands,
    ) {
        if completed.is_empty() {
            return;
        }
        for (entity, swap) in &swaps {
            let directory = swap.target.parent().unwrap();
            if !requests.iter().any(|(request, subscriber)| {
                request.source.path().starts_with(directory) && completed.contains(subscriber.0)
            }) {
                continue;
            }
            std::fs::rename(&swap.target, &swap.backup).unwrap();
            std::fs::rename(&swap.replacement, &swap.target).unwrap();
            commands.entity(entity).despawn();
        }
    }
}

#[test]
fn significant_project_path_spaces_preserve_request_and_native_refs() {
    let repo = Repository::with_suffix(" ");
    let path = repo.path().to_path_buf();
    let mut pages = BranchPages::new(repo);
    let page = pages.page();
    pages.request(page, &path, 1);
    let response = pages.wait(page, 1);
    assert_eq!(response.project, path.to_string_lossy());
    assert!(
        response
            .branches
            .iter()
            .any(|branch| branch.branch == "topic")
    );
}

#[cfg(unix)]
#[test]
fn a_temporarily_retargeted_alias_stays_refused_after_native_drain() {
    let repo = Repository::new();
    let other = Repository::new();
    let path = repo.path().to_path_buf();
    let temporary = TestTempDir::new("vmux-start-alias").unwrap();
    let alias = temporary.join("project");
    std::os::unix::fs::symlink(&path, &alias).unwrap();
    let mut pages = BranchPages::new(repo);
    let blocked = pages.blocked();
    let page = pages.page();
    pages.request(page, &alias, 1);
    let operation = pages.operation(page);
    pages.0.update();
    std::fs::remove_file(&alias).unwrap();
    std::os::unix::fs::symlink(other.path(), &alias).unwrap();
    pages.0.update();
    std::fs::remove_file(&alias).unwrap();
    std::os::unix::fs::symlink(&path, &alias).unwrap();
    pages.0.update();
    drop(blocked);
    assert!(pages.wait(page, 1).branches.is_empty());
    assert_eq!(
        pages.0.world().get::<OperationState>(operation),
        Some(&OperationState::Failed)
    );
}

#[cfg(unix)]
#[test]
fn refusing_one_alias_does_not_refuse_its_shared_repository_subscriber() {
    let repo = Repository::new();
    let other = Repository::new();
    let path = repo.path().to_path_buf();
    let temporary = TestTempDir::new("vmux-start-alias").unwrap();
    let alias = temporary.join("project");
    std::os::unix::fs::symlink(&path, &alias).unwrap();
    let mut pages = BranchPages::new(repo);
    let blocked = pages.blocked();
    let refused = pages.page();
    let accepted = pages.page();
    pages.request(refused, &alias, 1);
    pages.request(accepted, &path, 1);
    let operation = pages.operation(refused);
    pages.0.update();
    std::fs::remove_file(&alias).unwrap();
    std::os::unix::fs::symlink(other.path(), &alias).unwrap();
    pages.0.update();
    std::fs::remove_file(&alias).unwrap();
    std::os::unix::fs::symlink(&path, &alias).unwrap();
    pages.0.update();
    drop(blocked);
    assert!(pages.wait(refused, 1).branches.is_empty());
    assert!(
        pages
            .wait(accepted, 1)
            .branches
            .iter()
            .any(|branch| branch.branch == "topic")
    );
    assert_eq!(
        pages.0.world().get::<OperationState>(operation),
        Some(&OperationState::Failed)
    );
}

#[test]
fn repository_metadata_replacement_before_publication_refuses_subdirectory_refs() {
    let repo = Repository::new();
    let other = Repository::new();
    let path = repo.path().join("nested");
    std::fs::create_dir(&path).unwrap();
    let mut pages = BranchPages::new(repo);
    pages.swap_metadata_before_publish(other.path());
    let page = pages.page();
    pages.request(page, &path, 1);
    let operation = pages.operation(page);
    assert!(pages.wait(page, 1).branches.is_empty());
    assert_eq!(
        pages.0.world().get::<OperationState>(operation),
        Some(&OperationState::Failed)
    );
}

#[test]
fn both_repository_subscribers_receive_actual_refs_and_checkout_holders() {
    let repo = Repository::new();
    let linked = TestTempDir::new("vmux-start-linked").unwrap();
    let path = linked.join("linked");
    repo.run(&[
        "worktree",
        "add",
        "-q",
        "-b",
        "linked",
        path.to_str().unwrap(),
    ]);
    let repo_path = repo.path().to_path_buf();
    let mut pages = BranchPages::new(repo);
    let first = pages.page();
    let second = pages.page();
    pages.request(first, &repo_path, 1);
    pages.request(second, &repo_path, 1);
    let first = pages.wait(first, 1);
    let second = pages.wait(second, 1);
    for output in [first, second] {
        assert_eq!(output.branches.len(), 3);
        let linked = output
            .branches
            .iter()
            .find(|branch| branch.branch == "linked")
            .unwrap();
        assert_eq!(
            PathBuf::from(&linked.checkout),
            path.canonicalize().unwrap()
        );
        let topic = output
            .branches
            .iter()
            .find(|branch| branch.branch == "topic")
            .unwrap();
        assert!(topic.checkout.is_empty());
    }
}

#[test]
fn duplicate_intent_publishes_once_and_a_new_request_observes_new_refs() {
    let repo = Repository::new();
    let repo_path = repo.path().to_path_buf();
    let mut pages = BranchPages::new(repo);
    let page = pages.page();
    pages.request(page, &repo_path, 1);
    pages.request(page, &repo_path, 1);
    pages.wait(page, 1);
    pages.1.run(&["branch", "created-later"]);
    pages.request(page, &repo_path, 2);
    let output = pages.wait(page, 2);
    assert!(
        output
            .branches
            .iter()
            .any(|branch| branch.branch == "created-later")
    );
    assert_eq!(
        pages
            .0
            .world()
            .resource::<Received>()
            .0
            .iter()
            .filter(|(_, result)| result.request_id == 1)
            .count(),
        1
    );
}

#[test]
fn closing_one_shared_reader_preserves_the_other_destination() {
    let repo = Repository::new();
    let repo_path = repo.path().to_path_buf();
    let mut pages = BranchPages::new(repo);
    let blocked = pages.blocked();
    let first = pages.page();
    let second = pages.page();
    pages.request(first, &repo_path, 1);
    pages.request(second, &repo_path, 1);
    pages.0.update();
    pages.0.world_mut().despawn(first);
    pages.0.update();
    drop(blocked);
    let output = pages.wait(second, 1);
    assert!(
        output
            .branches
            .iter()
            .any(|branch| branch.branch == "topic")
    );
    assert!(
        !pages
            .0
            .world()
            .resource::<Received>()
            .0
            .iter()
            .any(|(owner, _)| *owner == first)
    );
}

#[test]
fn the_last_closed_owner_retains_native_work_until_drain() {
    let repo = Repository::new();
    let repo_path = repo.path().to_path_buf();
    let mut pages = BranchPages::new(repo);
    let blocked = pages.blocked();
    let page = pages.page();
    pages.request(page, &repo_path, 1);
    pages.0.update();
    let read = pages
        .0
        .world_mut()
        .query_filtered::<Entity, With<BranchRead>>()
        .single(pages.0.world())
        .unwrap();
    let operation = pages
        .0
        .world_mut()
        .query_filtered::<Entity, With<BranchRequest>>()
        .single(pages.0.world())
        .unwrap();
    pages.0.world_mut().despawn(page);
    TestDriver(&mut pages.0).update_n(2);
    assert!(pages.0.world().get_entity(read).is_ok());
    assert!(pages.0.world().get_entity(operation).is_ok());
    drop(blocked);
    TestDriver(&mut pages.0)
        .drive_until(Duration::from_secs(5), |world| {
            world.get_entity(read).is_err()
        })
        .unwrap();
    assert!(pages.0.world().resource::<Received>().0.is_empty());
    assert_eq!(
        pages.0.world().get::<OperationState>(operation),
        Some(&OperationState::Canceled)
    );
}

#[cfg(unix)]
#[test]
fn retargeting_an_accepted_alias_refuses_foreign_ref_publication() {
    let first = Repository::new();
    let second = Repository::new();
    second.run(&["branch", "foreign"]);
    let temporary = TestTempDir::new("vmux-start-alias").unwrap();
    let alias = temporary.join("project");
    std::os::unix::fs::symlink(first.path(), &alias).unwrap();
    let mut pages = BranchPages::new(first);
    let page = pages.page();
    pages.request(page, &alias, 1);
    std::fs::remove_file(&alias).unwrap();
    std::os::unix::fs::symlink(second.path(), &alias).unwrap();
    assert!(pages.wait(page, 1).branches.is_empty());
}

#[test]
fn a_replaced_page_does_not_receive_an_old_branch_response() {
    let repo = Repository::new();
    let repo_path = repo.path().to_path_buf();
    let mut pages = BranchPages::new(repo);
    let blocked = pages.blocked();
    let page = pages
        .0
        .world_mut()
        .spawn(PageMetadata {
            url: "vmux://start/".into(),
            ..Default::default()
        })
        .id();
    pages.request(page, &repo_path, 1);
    pages.0.update();
    pages
        .0
        .world_mut()
        .get_mut::<PageMetadata>(page)
        .unwrap()
        .url = "vmux://knowledge/".into();
    pages.0.update();
    drop(blocked);
    TestDriver(&mut pages.0)
        .drive_until(Duration::from_secs(5), |world| {
            !world
                .iter_entities()
                .any(|entity| entity.contains::<BranchRead>())
        })
        .unwrap();
    assert!(pages.0.world().resource::<Received>().0.is_empty());
}
