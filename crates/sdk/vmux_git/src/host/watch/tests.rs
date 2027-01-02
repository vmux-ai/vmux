use std::fs;
use std::slice;
use std::sync::{Arc, mpsc};
use std::task::{Wake, Waker};
use std::time::Duration;
use vmux_ecs::time::{ClockAdvanced, TimePlugin};

use vmux_ecs::channel::ChannelWake;
use vmux_ecs::time::Clock;
use vmux_ecs::watch::{
    FileWatch, FileWatchEvent, FileWatchEventKind, FileWatchSet, WatchError, Watching,
};

use super::pipeline::TargetRegistration;
use super::targets::{GitWatchKind, GitWatchRelevanceBatch, GitWatchRelevanceOutput};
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
    let dir = tempfile::tempdir().unwrap();
    let root = PathBuf::from(PathIdentity::resolve(dir.path()));
    let (wake_tx, wake_rx) = mpsc::channel();
    let mut app = App::new();
    app.add_plugins((TimePlugin, WatchPlugin));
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
    assert!(app.world().non_send::<GitWatch>().wake.is_some());

    let target = GitWatchTarget {
        path: root.clone(),
        recursive: true,
        kind: GitWatchKind::Worktree,
    };
    assert!(
        WatchDirty::from((
            &mut *app.world_mut().non_send_mut::<GitWatch>(),
            slice::from_ref(&target),
        ))
        .0
    );
    app.update();
    while wake_rx.try_recv().is_ok() {}

    app.world_mut().write_message(FileWatchEvent::changed(
        vec![root.join("file.rs")],
        FileWatchEventKind::Modified,
    ));
    app.update();
    assert!(
        wake_rx.recv_timeout(Duration::from_secs(5)).is_ok(),
        "late-inserted JobWake must wake on coalesced watch batch"
    );
}

#[test]
fn failed_watch_batches_preserve_previously_registered_files() {
    let retained = tempfile::tempdir().unwrap();
    let added = tempfile::tempdir().unwrap();
    let (wake_tx, wake_rx) = mpsc::channel();
    let mut app = App::new();
    app.add_plugins((TimePlugin, WatchPlugin))
        .insert_resource(ChannelWake(Waker::from(Arc::new(TestWake(wake_tx)))))
        .init_resource::<RecordedWatchPaths>()
        .add_systems(Update, record_paths.after(FileWatchSet::Reconcile));
    app.update();

    let previous = GitWatchTarget {
        path: PathBuf::from(PathIdentity::resolve(retained.path())),
        recursive: true,
        kind: GitWatchKind::Worktree,
    };
    assert!(
        WatchDirty::from((
            &mut *app.world_mut().non_send_mut::<GitWatch>(),
            slice::from_ref(&previous),
        ))
        .0
    );
    app.update();

    let targets = [
        GitWatchTarget {
            path: PathBuf::from(PathIdentity::resolve(added.path())),
            recursive: true,
            kind: GitWatchKind::Worktree,
        },
        GitWatchTarget {
            path: PathBuf::from(PathIdentity::resolve(added.path().join("missing"))),
            recursive: true,
            kind: GitWatchKind::Worktree,
        },
    ];
    assert!(
        WatchDirty::from((
            &mut *app.world_mut().non_send_mut::<GitWatch>(),
            targets.as_slice(),
        ))
        .0
    );
    app.update();

    let mut registrations = app
        .world_mut()
        .query_filtered::<(&FileWatch, Has<Watching>, Has<WatchError>), With<TargetRegistration>>();
    let mut retained_watching = false;
    let mut missing_errored = false;
    for (watch, watching, errored) in registrations.iter(app.world()) {
        if watch.path == previous.path {
            retained_watching = watching;
        }
        if watch.path == targets[1].path {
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
    fs::write(retained.path().join("retained.txt"), "changed").unwrap();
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
    let root = PathBuf::from(PathIdentity::resolve(repo.path()));
    let git_dir = PathBuf::from(PathIdentity::resolve(repo.path().join(".git")));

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
    let worktree_root = PathBuf::from(PathIdentity::resolve(&worktree));
    let common = PathBuf::from(PathIdentity::resolve(repo.path().join(".git")));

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
    fs::create_dir(&repo).unwrap();
    test_repo::run(&repo, &["init", "-q", "-b", "main"]);

    let subscription = GitWatchSubscription::try_from(repo.as_path()).unwrap();
    let git_dir = PathBuf::from(PathIdentity::resolve(repo.join(".git")));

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
    let first_info = super::super::worktree::RepoInfo::try_from(first.path()).unwrap();
    let first_targets = GitWatchTarget::for_checkout(&first_file).unwrap().1;
    let second_targets = GitWatchTarget::for_checkout(&second_file).unwrap().1;
    let entity = Entity::from_bits(1);
    let mut watch = GitWatch::test();

    watch.subscribe_file_now(entity, &first_file).unwrap();
    assert!(WatchDirty::from((&mut watch, first.path(), Some(&first_info))).0);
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
    let _ = SubscribedRepoRoot::from((
        &mut watch,
        first_entity,
        first.path(),
        GitSubscriptionKind::Page,
        GitWatchSubscription::try_from(first.path()).unwrap(),
    ));
    let _ = SubscribedRepoRoot::from((
        &mut watch,
        second_entity,
        second.path(),
        GitSubscriptionKind::Page,
        GitWatchSubscription::try_from(second.path()).unwrap(),
    ));

    let changed = HashSet::from([PathBuf::from(PathIdentity::resolve(
        first.path().join("a.txt"),
    ))]);
    let matching = |watch: &GitWatch| -> HashSet<Entity> {
        watch
            .subscription_owners
            .iter()
            .filter(|(t, _)| {
                changed
                    .iter()
                    .any(|p| WatchDirty::from((*t, p.as_path())).0)
            })
            .flat_map(|(_, entities)| entities.iter().copied())
            .collect()
    };

    assert_eq!(matching(&watch), HashSet::from([first_entity]));
    let _ = WatchDirty::from((&mut watch, first_entity));
    assert!(matching(&watch).is_empty());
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

    assert!(!WatchDirty::from((&mut watch, slice::from_ref(&target))).0);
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
    let _ = SubscribedRepoRoot::from((
        &mut watch,
        entity,
        repository.path(),
        GitSubscriptionKind::Page,
        GitWatchSubscription {
            repo_root: repository.path().to_path_buf(),
            targets: vec![target.clone()],
        },
    ));
    assert!(!watch.subscriptions[&entity].complete);

    let released = watch.watch_references.keys().next().cloned().unwrap();
    watch.watch_references.remove(&released);
    let _ = WatchDirty::from((
        &mut watch,
        entity,
        Instant::now() + RepoInfoCache::WATCH_RETRY_DELAY,
    ));

    assert!(watch.subscriptions[&entity].complete);
    assert_eq!(watch.watch_references.get(&target), Some(&1));
}

#[test]
fn event_burst_collapses_to_one_overflow_refresh() {
    let repo = test_repo::init();
    let info = super::super::worktree::RepoInfo::try_from(repo.path()).unwrap();
    let root = PathBuf::from(PathIdentity::resolve(repo.path()));
    let clock = Clock::from((Instant::now(), 1_700_000_000_000));
    let mut app = App::new();
    app.insert_resource(clock.clone())
        .add_plugins((TimePlugin, WatchPlugin));
    app.update();

    let owner = app.world_mut().spawn_empty().id();
    {
        let mut cache = app
            .world_mut()
            .query::<&mut RepoInfoCache>()
            .single_mut(app.world_mut())
            .unwrap();
        let entry_path = cache.store.index.entry_path(&root);
        let _ = RepoInfo::try_from((&mut cache.store, owner, root.as_path(), false));
        if let Some(entry) = cache.store.entries.get_mut(&entry_path) {
            entry.loaded = true;
            entry.dirty = false;
            entry.branches_dirty = false;
        }
        cache.store.dirty.clear();
        cache.store.maintenance_dirty = false;
    }
    assert!(
        WatchDirty::from((
            &mut *app.world_mut().non_send_mut::<GitWatch>(),
            root.as_path(),
            Some(&info),
        ))
        .0
    );
    app.update();

    let paths: Vec<PathBuf> = (0..=RepoInfoCache::WATCH_EVENT_LIMIT)
        .map(|index| root.join(format!("burst-{index}.rs")))
        .collect();
    app.world_mut()
        .write_message(FileWatchEvent::changed(paths, FileWatchEventKind::Modified));
    app.update();
    let entry_path = PathBuf::from(PathIdentity::resolve(repo.path()));
    assert!(
        !app.world_mut()
            .query::<&RepoInfoCache>()
            .single(app.world())
            .unwrap()
            .store
            .pending_tasks
            .contains_key(&entry_path)
    );

    let _ = ClockAdvanced::from((&*clock, RepoInfoCache::WATCH_DEBOUNCE));
    app.update();

    let cache = app
        .world_mut()
        .query::<&RepoInfoCache>()
        .single(app.world())
        .unwrap();
    assert!(cache.store.pending_tasks.contains_key(&entry_path));
}

#[test]
fn relevance_batch_ignores_ignored_worktree_paths() {
    let repo = test_repo::init();
    test_repo::write(repo.path(), ".gitignore", "target/\n");
    fs::create_dir_all(repo.path().join("target")).unwrap();
    fs::create_dir_all(repo.path().join("src")).unwrap();
    let ignored = PathBuf::from(PathIdentity::resolve(test_repo::write(
        repo.path(),
        "target/cache.bin",
        "ignored\n",
    )));
    let source = PathBuf::from(PathIdentity::resolve(test_repo::write(
        repo.path(),
        "src/lib.rs",
        "fn source() {}\n",
    )));
    let root = PathBuf::from(PathIdentity::resolve(repo.path()));
    let target = GitWatchTarget {
        path: root,
        recursive: true,
        kind: GitWatchKind::Worktree,
    };
    let entity = Entity::from_bits(1);
    let mut ignored_batch = GitWatchRelevanceBatch::default();
    let ignored_set = HashSet::from([ignored]);
    ignored_batch.extend([(entity, slice::from_ref(&target), &ignored_set)]);
    let mut source_batch = GitWatchRelevanceBatch::default();
    let source_set = HashSet::from([source]);
    source_batch.extend([(entity, slice::from_ref(&target), &source_set)]);

    assert!(
        !GitWatchRelevanceOutput::from(ignored_batch)
            .entities
            .contains_key(&entity)
    );
    assert!(
        GitWatchRelevanceOutput::from(source_batch)
            .entities
            .contains_key(&entity)
    );
}

#[test]
fn watch_target_matching_respects_recursion() {
    let root = PathBuf::from(PathIdentity::resolve(Path::new("/tmp/vmux-git-watch")));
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

    assert!(WatchDirty::from((&direct, root.join("index").as_path())).0);
    assert!(!WatchDirty::from((&direct, root.join("index.lock").as_path())).0);
    assert!(!WatchDirty::from((&direct, root.join("refs/heads/main").as_path())).0);
    assert!(WatchDirty::from((&recursive, root.join("refs/heads/main").as_path())).0);
    assert!(!WatchDirty::from((&recursive, root.join("refs/heads/main.lock").as_path())).0);

    let worktree = GitWatchTarget {
        path: root.clone(),
        recursive: true,
        kind: GitWatchKind::Worktree,
    };
    assert!(WatchDirty::from((&worktree, root.join("Cargo.lock").as_path())).0);
    assert!(!WatchDirty::from((&worktree, root.join(".git/index").as_path())).0);
}

#[test]
fn repo_info_targets_cover_the_checkout_and_git_metadata() {
    let repo = test_repo::init();
    let file = test_repo::write(repo.path(), "a.txt", "one\n");
    test_repo::run(repo.path(), &["add", "a.txt"]);
    test_repo::run(repo.path(), &["commit", "-qm", "init"]);
    let info = super::super::worktree::RepoInfo::try_from(repo.path()).unwrap();
    let targets = GitWatchSubscription::from((repo.path(), Some(&info))).targets;

    let file = PathBuf::from(PathIdentity::resolve(&file));
    let head = PathBuf::from(PathIdentity::resolve(info.git_dir.join("HEAD")));
    let lock = PathBuf::from(PathIdentity::resolve(info.git_dir.join("index.lock")));

    assert!(
        targets
            .iter()
            .any(|target| WatchDirty::from((target, file.as_path())).0)
    );
    assert!(
        targets
            .iter()
            .any(|target| WatchDirty::from((target, head.as_path())).0)
    );
    assert!(
        targets
            .iter()
            .all(|target| !WatchDirty::from((target, lock.as_path())).0)
    );
}
