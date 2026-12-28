use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

use super::*;
use crate::event::{RepositoryRequest, RepositorySnapshot};
use crate::host::controller::ControllerPlugin;
use crate::host::job_runner::JobPlugin;
use crate::host::repository::{RepositorySnapshot as SnapshotLoader, test_repo};
use crate::host::state::{GitState, StatePlugin};
use crate::state::RepositoryUiState;
use vmux_ecs::UiEvent;

struct ReadPages(App);

impl ReadPages {
    fn new() -> Self {
        let mut app = App::new();
        app.add_plugins((
            vmux_ecs::UiIpcPlugin,
            vmux_job::JobsPlugin,
            StatePlugin,
            JobPlugin,
            ControllerPlugin,
        ));
        Self(app)
    }

    fn open(&mut self, path: &Path) -> Entity {
        let page = self
            .0
            .world_mut()
            .spawn((GitState::default(), vmux_ecs::PagePresented))
            .id();
        self.request(page, path);
        page
    }

    fn request(&mut self, page: Entity, path: &Path) {
        let request_id = self
            .0
            .world()
            .get::<GitState>(page)
            .unwrap()
            .snapshot
            .repository_request_id
            + 1;
        self.0.world_mut().trigger(UiEvent {
            page,
            payload: RepositoryRequest {
                request_id,
                ..RepositoryRequest::at(path.to_string_lossy().into_owned())
            },
        });
    }

    fn wait(&mut self, page: Entity) -> RepositorySnapshot {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            self.0.update();
            let state = self.0.world().get::<GitState>(page).unwrap();
            if !state.snapshot.loading {
                return state.snapshot.repository.clone().unwrap();
            }
            assert!(Instant::now() < deadline, "{}", state.snapshot.message);
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn hold(&mut self, root: &Path) -> (Entity, mpsc::Sender<()>) {
        self.0.world_mut().flush();
        let jobs = self
            .0
            .world_mut()
            .query_filtered::<Entity, With<RepositoryJob>>()
            .iter(self.0.world())
            .collect::<Vec<_>>();
        let (started_tx, started_rx) = mpsc::sync_channel(0);
        let (release_tx, release_rx) = mpsc::channel();
        let source = SourceIdentity::capture(root);
        let path = root.to_path_buf();
        let task = self
            .0
            .world()
            .resource::<Runtime>()
            .interactive
            .try_spawn(None, move || {
                started_tx.send(()).unwrap();
                release_rx.recv().unwrap();
                RepositoryOutput(
                    SnapshotLoader(&path)
                        .load_summary()
                        .map(Arc::new)
                        .map_err(|error| GitOperationError { message: error.0 }),
                )
            })
            .ok()
            .unwrap();
        started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        let entity = self
            .0
            .world_mut()
            .spawn((
                RepositoryRead {
                    source,
                    started: Instant::now(),
                },
                ReadTask(task),
            ))
            .id();
        for job in jobs {
            self.0
                .world_mut()
                .entity_mut(job)
                .insert((GitJobRunning, RepositorySubscriber(entity)));
        }
        (entity, release_tx)
    }

    fn subscribed(&mut self, read: Entity, count: usize) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            self.0.update();
            let mut query = self.0.world_mut().query::<&RepositorySubscriber>();
            if query
                .iter(self.0.world())
                .filter(|subscriber| subscriber.0 == read)
                .count()
                == count
            {
                return;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

#[test]
fn closing_one_repository_page_preserves_the_other_subscriber() {
    let repo = test_repo::init();
    let nested = repo.path().join("nested");
    std::fs::create_dir(&nested).unwrap();
    test_repo::write(repo.path(), "file.txt", "untracked\n");
    let mut pages = ReadPages::new();
    let first = pages.open(repo.path());
    let second = pages.open(&nested);
    let (read, release) = pages.hold(repo.path());
    pages.subscribed(read, 2);
    pages.0.world_mut().entity_mut(first).remove::<GitState>();
    pages.0.update();
    assert!(pages.0.world().get_entity(read).is_ok());
    release.send(()).unwrap();
    let repository = pages.wait(second);
    assert_eq!(repository.branch, "main");
    assert!(
        repository
            .files
            .iter()
            .any(|file| file.path_bytes == b"file.txt")
    );
    assert_eq!(
        PathIdentity::resolve(&repository.repo_root),
        PathIdentity::resolve(repo.path())
    );
}

#[test]
fn the_last_subscriber_and_native_read_survive_until_drain() {
    let repo = test_repo::init();
    let mut pages = ReadPages::new();
    let page = pages.open(repo.path());
    let (read, release) = pages.hold(repo.path());
    pages.subscribed(read, 1);
    let job = pages
        .0
        .world_mut()
        .query::<(Entity, &RepositorySubscriber)>()
        .iter(pages.0.world())
        .find(|(_, subscriber)| subscriber.0 == read)
        .unwrap()
        .0;
    pages.0.world_mut().entity_mut(page).remove::<GitState>();
    pages.0.update();
    assert!(pages.0.world().get_entity(read).is_ok());
    assert!(pages.0.world().get_entity(job).is_ok());
    release.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while pages.0.world().get_entity(job).is_ok() || pages.0.world().get_entity(read).is_ok() {
        pages.0.update();
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn a_newer_repository_request_waits_for_retired_io_to_drain() {
    let repo = test_repo::init();
    test_repo::run(repo.path(), &["commit", "--allow-empty", "-qm", "base"]);
    let mut pages = ReadPages::new();
    let page = pages.open(repo.path());
    let (read, release) = pages.hold(repo.path());
    pages.subscribed(read, 1);
    test_repo::run(repo.path(), &["checkout", "-qb", "new-branch"]);
    pages.request(page, repo.path());
    pages.0.update();
    assert!(pages.0.world().get_entity(read).is_ok());
    assert!(
        pages
            .0
            .world()
            .get::<GitState>(page)
            .unwrap()
            .snapshot
            .loading
    );
    release.send(()).unwrap();
    assert_eq!(pages.wait(page).branch, "new-branch");
    assert!(pages.0.world().get_entity(read).is_err());
}

#[cfg(unix)]
#[test]
fn a_retargeted_requested_alias_cannot_publish_another_repository() {
    let first = test_repo::init();
    let second = test_repo::init();
    let parent = tempfile::tempdir().unwrap();
    let alias = parent.path().join("repository");
    std::os::unix::fs::symlink(first.path(), &alias).unwrap();
    let mut pages = ReadPages::new();
    let page = pages.open(&alias);
    std::fs::remove_file(&alias).unwrap();
    std::os::unix::fs::symlink(second.path(), &alias).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        pages.0.update();
        let state = pages.0.world().get::<GitState>(page).unwrap();
        if !state.snapshot.loading {
            assert_eq!(state.snapshot.message, "Git repository source changed");
            assert!(state.snapshot.repository.is_none());
            break;
        }
        assert!(Instant::now() < deadline);
    }
}

#[cfg(unix)]
#[test]
fn a_loaded_page_context_refuses_a_retargeted_repository_alias() {
    let first = test_repo::init();
    let second = test_repo::init();
    test_repo::run(
        second.path(),
        &["symbolic-ref", "HEAD", "refs/heads/second"],
    );
    let parent = tempfile::tempdir().unwrap();
    let alias = parent.path().join("repository");
    std::os::unix::fs::symlink(first.path(), &alias).unwrap();
    let mut pages = ReadPages::new();
    let page = pages.open(&alias);
    assert_eq!(pages.wait(page).branch, "main");
    std::fs::remove_file(&alias).unwrap();
    std::os::unix::fs::symlink(second.path(), &alias).unwrap();
    pages
        .0
        .world_mut()
        .trigger(vmux_ecs::UiStateWrite::<RepositoryUiState>::from_event(
            page,
            &crate::state::PageContext {
                working_directory: alias.to_string_lossy().into_owned(),
                page_url: crate::DEFAULT_ROUTE_PREFIX.into(),
            },
        ));
    let repository = pages.wait(page);
    assert_eq!(repository.branch, "second");
    assert_eq!(
        PathIdentity::resolve(&repository.repo_root),
        PathIdentity::resolve(second.path())
    );
}

#[cfg(unix)]
#[test]
fn retention_uses_the_accepted_alias_identity_before_page_removal() {
    let first = test_repo::init();
    let second = test_repo::init();
    let parent = tempfile::tempdir().unwrap();
    let alias = parent.path().join("repository");
    std::os::unix::fs::symlink(first.path(), &alias).unwrap();
    let mut pages = ReadPages::new();
    let page = pages.open(&alias);
    assert_eq!(pages.wait(page).branch, "main");
    std::fs::remove_file(&alias).unwrap();
    std::os::unix::fs::symlink(second.path(), &alias).unwrap();
    pages.0.world_mut().entity_mut(page).remove::<GitState>();
    let mut context =
        bevy_ecs::system::SystemState::<Query<super::super::state::RetainedPageData>>::new(
            pages.0.world_mut(),
        );
    let mut entries = context.get_mut(pages.0.world_mut()).unwrap();
    assert!(
        super::super::state::RetainedPages(&mut entries)
            .restore(&alias.to_string_lossy())
            .is_none()
    );
}

#[test]
fn linked_worktrees_keep_their_own_repository_observations() {
    let repo = test_repo::init();
    test_repo::run(repo.path(), &["commit", "--allow-empty", "-qm", "base"]);
    let temporary = tempfile::tempdir().unwrap();
    let linked = temporary.path().join("linked");
    test_repo::run(
        repo.path(),
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "linked",
            linked.to_str().unwrap(),
        ],
    );
    let mut pages = ReadPages::new();
    let main = pages.open(repo.path());
    let worktree = pages.open(&linked);
    assert_eq!(pages.wait(main).branch, "main");
    let linked = pages.wait(worktree);
    assert_eq!(linked.branch, "linked");
    assert!(linked.is_worktree);
}

#[test]
fn a_nested_repository_read_primes_a_new_root_request() {
    let repo = test_repo::init();
    let nested = repo.path().join("nested");
    std::fs::create_dir(&nested).unwrap();
    test_repo::write(repo.path(), "file.txt", "untracked\n");
    let mut pages = ReadPages::new();
    let page = pages.open(&nested);
    pages.wait(page);
    pages.request(page, repo.path());
    pages.0.world_mut().flush();
    let state = pages.0.world().get::<GitState>(page).unwrap();
    assert!(state.snapshot.loading);
    let repository = state.snapshot.repository.as_ref().unwrap();
    assert_eq!(repository.branch, "main");
    assert!(
        repository
            .files
            .iter()
            .any(|file| file.path_bytes == b"file.txt")
    );
}

#[test]
fn a_replaced_discovered_git_marker_refuses_read_admission() {
    let repo = test_repo::init();
    let nested = repo.path().join("nested");
    std::fs::create_dir(&nested).unwrap();
    let mut pages = ReadPages::new();
    let page = pages.open(&nested);
    pages.0.world_mut().flush();
    let job = pages
        .0
        .world_mut()
        .query_filtered::<Entity, With<RepositoryJob>>()
        .single(pages.0.world())
        .unwrap();
    let (repository, is_worktree) = RepositoryQuery(&nested).discover_with_worktree().unwrap();
    let source = SourceIdentity::capture(&repository.0);
    pages.0.world_mut().entity_mut(job).insert((
        GitJobRunning,
        RepositoryDiscovery {
            repository,
            is_worktree,
            source,
        },
    ));
    let saved = tempfile::tempdir().unwrap();
    std::fs::rename(repo.path().join(".git"), saved.path().join("old-git")).unwrap();
    test_repo::run(repo.path(), &["init", "-q", "--initial-branch=replacement"]);
    pages.0.update();
    let state = pages.0.world().get::<GitState>(page).unwrap();
    assert!(!state.snapshot.loading);
    assert_eq!(state.snapshot.message, "Git repository source changed");
    assert!(state.snapshot.repository.is_none());
}

#[cfg(unix)]
#[test]
fn a_changed_context_source_is_refused_before_probe_admission() {
    let first = test_repo::init();
    let second = test_repo::init();
    let parent = tempfile::tempdir().unwrap();
    let alias = parent.path().join("repository");
    std::os::unix::fs::symlink(first.path(), &alias).unwrap();
    let mut pages = ReadPages::new();
    let page = pages.0.world_mut().spawn(GitState::default()).id();
    pages
        .0
        .world_mut()
        .trigger(vmux_ecs::UiStateWrite::<RepositoryUiState>::from_event(
            page,
            &crate::state::PageContext {
                working_directory: alias.to_string_lossy().into_owned(),
                page_url: crate::DEFAULT_ROUTE_PREFIX.into(),
            },
        ));
    pages.0.world_mut().flush();
    std::fs::remove_file(&alias).unwrap();
    std::os::unix::fs::symlink(second.path(), &alias).unwrap();
    pages.0.update();
    let state = pages.0.world().get::<GitState>(page).unwrap();
    assert!(!state.snapshot.loading);
    assert_eq!(state.snapshot.message, "Git repository source changed");
    assert!(state.snapshot.repository.is_none());
}

#[test]
fn rewriting_a_worktree_git_file_refuses_its_retained_page() {
    let first = test_repo::init();
    let second = test_repo::init();
    test_repo::run(first.path(), &["commit", "--allow-empty", "-qm", "base"]);
    let temporary = tempfile::tempdir().unwrap();
    let linked = temporary.path().join("linked");
    test_repo::run(
        first.path(),
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "linked",
            linked.to_str().unwrap(),
        ],
    );
    let mut pages = ReadPages::new();
    let page = pages.open(&linked);
    assert_eq!(pages.wait(page).branch, "linked");
    let marker = linked.join(".git");
    let previous_inode = std::fs::metadata(&marker).unwrap().ino();
    std::fs::write(
        &marker,
        format!("gitdir: {}\n", second.path().join(".git").display()),
    )
    .unwrap();
    assert_eq!(std::fs::metadata(&marker).unwrap().ino(), previous_inode);
    pages.0.world_mut().entity_mut(page).remove::<GitState>();
    pages.0.world_mut().flush();
    let mut context =
        bevy_ecs::system::SystemState::<Query<super::super::state::RetainedPageData>>::new(
            pages.0.world_mut(),
        );
    let mut entries = context.get_mut(pages.0.world_mut()).unwrap();
    assert!(
        super::super::state::RetainedPages(&mut entries)
            .restore(&linked.to_string_lossy())
            .is_none()
    );
}
