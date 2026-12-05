use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Wake, Waker};
use std::time::Duration;

use vmux_ecs::channel::ChannelWake;
use vmux_ecs::watch::{FileWatch, FileWatchEvent, FileWatchSet, WatchError, Watching};

use super::pipeline::TargetRegistration;
use super::targets::{GitWatchKind, GitWatchRelevanceBatch};
use super::*;
use crate::host::repository::test_repo;

struct TestWake(mpsc::Sender<()>);

impl Wake for TestWake {
    fn wake(self: Arc<Self>) {
        let _ = self.0.send(());
    }

    fn wake_by_ref(self: &Arc<Self>) {
        let _ = self.0.send(());
    }
}

#[derive(Resource, Default)]
struct RecordedWatchPaths(Vec<PathBuf>);

fn record_paths(
    mut events: MessageReader<FileWatchEvent>,
    mut recorded: ResMut<RecordedWatchPaths>,
) {
    for event in events.read() {
        recorded.0.extend(event.paths.iter().cloned());
    }
}

#[test]
fn late_job_wake_updates_watch_worker_and_repo_info_cache() {
    let (wake_tx, wake_rx) = mpsc::channel();
    let mut app = App::new();
    app.add_plugins(WatchPlugin);
    app.update();

    app.insert_resource(vmux_ecs::JobWake(Waker::from(Arc::new(TestWake(wake_tx)))));
    app.update();

    let cache_has_wake = app
        .world_mut()
        .query::<&RepoInfoCache>()
        .iter(app.world())
        .next()
        .is_some_and(|cache| cache.wake.is_some());
    assert!(cache_has_wake);
    assert!(app.world().non_send::<GitWatch>().wake.is_set());

    app.world()
        .non_send::<GitWatch>()
        .tx
        .as_ref()
        .expect("watch sender")
        .send(vec![PathBuf::from("/tmp/example/file.rs")]);
    assert!(
        wake_rx.recv_timeout(Duration::from_secs(5)).is_ok(),
        "late-inserted JobWake must wake on debounced watch batch"
    );
}

#[test]
fn failed_watch_batches_preserve_previously_registered_files() {
    let retained = tempfile::tempdir().unwrap();
    let added = tempfile::tempdir().unwrap();
    let (wake_tx, wake_rx) = mpsc::channel();
    let mut app = App::new();
    app.add_plugins(WatchPlugin)
        .insert_resource(ChannelWake(Waker::from(Arc::new(TestWake(wake_tx)))))
        .init_resource::<RecordedWatchPaths>()
        .add_systems(Update, record_paths.after(FileWatchSet::Reconcile));
    app.update();

    let previous = GitWatchTarget {
        path: PathIdentity::resolve(retained.path()).into_path_buf(),
        recursive: true,
        kind: GitWatchKind::Worktree,
    };
    assert!(
        app.world_mut()
            .non_send_mut::<GitWatch>()
            .acquire_targets(std::slice::from_ref(&previous))
    );
    app.update();

    let targets = [
        GitWatchTarget {
            path: PathIdentity::resolve(added.path()).into_path_buf(),
            recursive: true,
            kind: GitWatchKind::Worktree,
        },
        GitWatchTarget {
            path: PathIdentity::resolve(added.path().join("missing")).into_path_buf(),
            recursive: true,
            kind: GitWatchKind::Worktree,
        },
    ];
    assert!(
        app.world_mut()
            .non_send_mut::<GitWatch>()
            .acquire_targets(&targets)
    );
    app.update();

    let mut registrations = app
        .world_mut()
        .query_filtered::<(&FileWatch, Has<Watching>, Has<WatchError>), With<TargetRegistration>>();
    let mut retained_watching = false;
    let mut missing_errored = false;
    for (watch, watching, errored) in registrations.iter(app.world()) {
        if watch.path() == previous.path {
            retained_watching = watching;
        }
        if watch.path() == targets[1].path {
            missing_errored = errored;
        }
    }
    assert!(retained_watching);
    assert!(missing_errored);

    while wake_rx.try_recv().is_ok() {}
    app.world_mut()
        .resource_mut::<RecordedWatchPaths>()
        .0
        .clear();
    std::fs::write(retained.path().join("retained.txt"), "changed").unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(
            !remaining.is_zero(),
            "the original file watch must survive a failed batch"
        );
        let _ = wake_rx.recv_timeout(remaining.min(Duration::from_millis(50)));
        app.update();
        if app
            .world()
            .resource::<RecordedWatchPaths>()
            .0
            .iter()
            .any(|path| path.ends_with("retained.txt"))
        {
            break;
        }
    }
}

#[test]
fn git_watch_targets_cover_index_and_refs() {
    let repo = test_repo::init();
    let file = test_repo::write(repo.path(), "a.txt", "one\n");
    let (_, targets) = GitWatchTarget::for_checkout(&file).unwrap();
    let root = PathIdentity::resolve(repo.path()).into_path_buf();
    let git_dir = PathIdentity::resolve(repo.path().join(".git")).into_path_buf();

    assert!(targets.contains(&GitWatchTarget {
        path: root,
        recursive: true,
        kind: GitWatchKind::Worktree,
    }));
    assert!(targets.contains(&GitWatchTarget {
        path: git_dir.clone(),
        recursive: false,
        kind: GitWatchKind::Metadata,
    }));
    assert!(targets.contains(&GitWatchTarget {
        path: git_dir.join("refs"),
        recursive: true,
        kind: GitWatchKind::Metadata,
    }));
}

#[test]
fn linked_worktree_targets_cover_private_and_common_git_dirs() {
    let repo = test_repo::init();
    test_repo::write(repo.path(), "a.txt", "one\n");
    test_repo::run(repo.path(), &["add", "a.txt"]);
    test_repo::run(repo.path(), &["commit", "-qm", "init"]);
    let parent = tempfile::tempdir().unwrap();
    let worktree = parent.path().join("linked");
    test_repo::run(
        repo.path(),
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "linked",
            worktree.to_str().unwrap(),
        ],
    );

    let (_, targets) = GitWatchTarget::for_checkout(&worktree.join("a.txt")).unwrap();
    let worktree_root = PathIdentity::resolve(&worktree).into_path_buf();
    let common = PathIdentity::resolve(repo.path().join(".git")).into_path_buf();

    assert!(targets.contains(&GitWatchTarget {
        path: worktree_root,
        recursive: true,
        kind: GitWatchKind::Worktree,
    }));
    assert!(targets.iter().any(|target| {
        !target.recursive
            && target.path != common
            && target.path.starts_with(common.join("worktrees"))
    }));
    assert!(targets.contains(&GitWatchTarget {
        path: common.clone(),
        recursive: false,
        kind: GitWatchKind::Metadata,
    }));
    assert!(targets.contains(&GitWatchTarget {
        path: common.join("refs"),
        recursive: true,
        kind: GitWatchKind::Metadata,
    }));
    assert!(targets.contains(&GitWatchTarget {
        path: common.join("worktrees"),
        recursive: true,
        kind: GitWatchKind::Metadata,
    }));
}

#[test]
fn watch_subscription_preserves_newlines_in_repository_paths() {
    let parent = tempfile::tempdir().unwrap();
    let repo = parent.path().join("repository\nname");
    std::fs::create_dir(&repo).unwrap();
    test_repo::run(&repo, &["init", "-q", "-b", "main"]);

    let subscription = GitWatchSubscription::read(&repo).unwrap();
    let git_dir = PathIdentity::resolve(repo.join(".git")).into_path_buf();

    assert!(subscription.targets.contains(&GitWatchTarget {
        path: git_dir,
        recursive: false,
        kind: GitWatchKind::Metadata,
    }));
}

#[test]
fn replacing_subscription_releases_only_unshared_watch_targets() {
    let first = test_repo::init();
    let second = test_repo::init();
    let first_file = test_repo::write(first.path(), "a.txt", "one\n");
    let second_file = test_repo::write(second.path(), "b.txt", "two\n");
    let first_info = super::super::worktree::RepoInfo::read(first.path()).unwrap();
    let first_targets = GitWatchTarget::for_checkout(&first_file).unwrap().1;
    let second_targets = GitWatchTarget::for_checkout(&second_file).unwrap().1;
    let entity = Entity::from_bits(1);
    let mut watch = GitWatch::test();

    watch.subscribe_file_now(entity, &first_file).unwrap();
    assert!(watch.subscribe_repo_info(first.path(), Some(&first_info)));
    assert!(first_targets.iter().all(|target| {
        watch
            .watch_references
            .get(target)
            .is_some_and(|references| *references == 2)
    }));

    watch.subscribe_file_now(entity, &second_file).unwrap();

    assert!(first_targets.iter().all(|target| {
        watch
            .watch_references
            .get(target)
            .is_some_and(|references| *references == 1)
    }));
    assert!(second_targets.iter().all(|target| {
        watch
            .watch_references
            .get(target)
            .is_some_and(|references| *references == 1)
    }));
}

#[test]
fn changed_paths_select_only_matching_subscription_owners() {
    let first = test_repo::init();
    let second = test_repo::init();
    let first_entity = Entity::from_bits(1);
    let second_entity = Entity::from_bits(2);
    let mut watch = GitWatch::test();
    watch
        .subscribe_page(
            first_entity,
            first.path(),
            GitWatchSubscription::read(first.path()).unwrap(),
        )
        .unwrap();
    watch
        .subscribe_page(
            second_entity,
            second.path(),
            GitWatchSubscription::read(second.path()).unwrap(),
        )
        .unwrap();

    let changed =
        HashSet::from([PathIdentity::resolve(first.path().join("a.txt")).into_path_buf()]);
    let owners = watch.matching_owners(&changed);

    assert_eq!(owners.entities, HashSet::from([first_entity]));
    watch.release_subscription(first_entity);
    assert!(watch.matching_owners(&changed).entities.is_empty());
}

#[test]
fn watch_target_limit_rejects_new_targets() {
    let mut watch = GitWatch::test();
    for index in 0..RepoInfoCache::WATCH_TARGET_LIMIT {
        watch.watch_references.insert(
            GitWatchTarget {
                path: PathBuf::from(format!("/tmp/vmux-git-watch-{index}")),
                recursive: false,
                kind: GitWatchKind::Metadata,
            },
            1,
        );
    }
    let target = GitWatchTarget {
        path: PathBuf::from("/tmp/vmux-git-watch-overflow"),
        recursive: false,
        kind: GitWatchKind::Metadata,
    };

    assert!(!watch.acquire_targets(std::slice::from_ref(&target)));
    assert_eq!(
        watch.watch_references.len(),
        RepoInfoCache::WATCH_TARGET_LIMIT
    );
    assert!(!watch.watch_references.contains_key(&target));
}

#[test]
fn incomplete_subscription_retries_after_capacity_is_released() {
    let repository = tempfile::tempdir().unwrap();
    let mut watch = GitWatch::test();
    for index in 0..RepoInfoCache::WATCH_TARGET_LIMIT {
        watch.watch_references.insert(
            GitWatchTarget {
                path: PathBuf::from(format!("/tmp/vmux-git-watch-retry-{index}")),
                recursive: false,
                kind: GitWatchKind::Metadata,
            },
            1,
        );
    }
    let target = GitWatchTarget {
        path: repository.path().to_path_buf(),
        recursive: false,
        kind: GitWatchKind::Metadata,
    };
    let entity = Entity::from_bits(1);
    watch
        .subscribe_page(
            entity,
            repository.path(),
            GitWatchSubscription {
                repo_root: repository.path().to_path_buf(),
                targets: vec![target.clone()],
            },
        )
        .unwrap();
    assert!(!watch.subscriptions[&entity].complete);

    let released = watch.watch_references.keys().next().cloned().unwrap();
    watch.watch_references.remove(&released);
    watch.retry_subscription(entity, Instant::now() + RepoInfoCache::WATCH_RETRY_DELAY);

    assert!(watch.subscriptions[&entity].complete);
    assert_eq!(watch.watch_references.get(&target), Some(&1));
}

#[test]
fn event_burst_collapses_to_one_overflow_refresh() {
    let mut batch = GitWatchBatch::default();
    batch.extend(
        (0..=RepoInfoCache::WATCH_EVENT_LIMIT)
            .map(|index| PathBuf::from(format!("/tmp/vmux-git-event-{index}"))),
    );

    assert!(batch.overflow);
    assert!(batch.paths.is_empty());
}

#[test]
fn relevance_batch_ignores_ignored_worktree_paths() {
    let repo = test_repo::init();
    test_repo::write(repo.path(), ".gitignore", "target/\n");
    std::fs::create_dir_all(repo.path().join("target")).unwrap();
    std::fs::create_dir_all(repo.path().join("src")).unwrap();
    let ignored = PathIdentity::resolve(test_repo::write(
        repo.path(),
        "target/cache.bin",
        "ignored\n",
    ))
    .into_path_buf();
    let source = PathIdentity::resolve(test_repo::write(
        repo.path(),
        "src/lib.rs",
        "fn source() {}\n",
    ))
    .into_path_buf();
    let root = PathIdentity::resolve(repo.path()).into_path_buf();
    let target = GitWatchTarget {
        path: root,
        recursive: true,
        kind: GitWatchKind::Worktree,
    };
    let entity = Entity::from_bits(1);
    let mut ignored_batch = GitWatchRelevanceBatch::default();
    ignored_batch.add_entity(
        entity,
        std::slice::from_ref(&target),
        &HashSet::from([ignored]),
    );
    let mut source_batch = GitWatchRelevanceBatch::default();
    source_batch.add_entity(
        entity,
        std::slice::from_ref(&target),
        &HashSet::from([source]),
    );

    assert!(!ignored_batch.read().entities.contains_key(&entity));
    assert!(source_batch.read().entities.contains_key(&entity));
}

#[test]
fn bounded_watch_sender_marks_overflow_when_full() {
    let (sender, receiver) = mpsc::sync_channel(1);
    let overflow = Arc::new(AtomicBool::new(false));
    let watch_sender = GitWatchSender {
        sender,
        overflow: Arc::clone(&overflow),
    };

    watch_sender.send(vec![PathBuf::from("/tmp/first")]);
    watch_sender.send(vec![PathBuf::from("/tmp/second")]);

    assert_eq!(receiver.recv().unwrap(), vec![PathBuf::from("/tmp/first")]);
    assert!(overflow.load(Ordering::Acquire));
}

#[test]
fn watch_target_matching_respects_recursion() {
    let root = PathIdentity::resolve(Path::new("/tmp/vmux-git-watch")).into_path_buf();
    let direct = GitWatchTarget {
        path: root.clone(),
        recursive: false,
        kind: GitWatchKind::Metadata,
    };
    let recursive = GitWatchTarget {
        path: root.clone(),
        recursive: true,
        kind: GitWatchKind::Metadata,
    };

    assert!(direct.matches(&root.join("index")));
    assert!(!direct.matches(&root.join("index.lock")));
    assert!(!direct.matches(&root.join("refs/heads/main")));
    assert!(recursive.matches(&root.join("refs/heads/main")));
    assert!(!recursive.matches(&root.join("refs/heads/main.lock")));

    let worktree = GitWatchTarget {
        path: root.clone(),
        recursive: true,
        kind: GitWatchKind::Worktree,
    };
    assert!(worktree.matches(&root.join("Cargo.lock")));
    assert!(!worktree.matches(&root.join(".git/index")));
}

#[test]
fn repo_info_targets_cover_the_checkout_and_git_metadata() {
    let repo = test_repo::init();
    let file = test_repo::write(repo.path(), "a.txt", "one\n");
    test_repo::run(repo.path(), &["add", "a.txt"]);
    test_repo::run(repo.path(), &["commit", "-qm", "init"]);
    let info = super::super::worktree::RepoInfo::read(repo.path()).unwrap();
    let targets = GitWatchTarget::for_repo_info(repo.path(), Some(&info));

    let file = PathIdentity::resolve(&file).into_path_buf();
    let head = PathIdentity::resolve(info.git_dir.join("HEAD")).into_path_buf();
    let lock = PathIdentity::resolve(info.git_dir.join("index.lock")).into_path_buf();

    assert!(targets.iter().any(|target| target.matches(&file)));
    assert!(targets.iter().any(|target| target.matches(&head)));
    assert!(targets.iter().all(|target| !target.matches(&lock)));
}
