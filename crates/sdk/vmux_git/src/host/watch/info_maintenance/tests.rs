use std::collections::{HashMap, HashSet};
use std::fs;
use std::iter;
#[cfg(unix)]
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};
use vmux_ecs::time::TimePlugin;

use bevy_app::{App, PostUpdate, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::PagePresented;
use vmux_path::PathIdentity;

use crate::host::repository::test_repo;
use crate::host::runtime::Runtime;
use crate::host::worktree::RepoInfo;

use super::super::info::{
    RepoInfoCache, RepoInfoEntryState, RepoInfoPathsObserved, RepoInfoSnapshot, RepoInfoStore,
};
use super::super::targets::GitWatchSubscription;
use super::super::{GitWatch, WatchDirty, WatchPlugin};
use super::{poll_loads, start_loads, sync_leases};

#[cfg(unix)]
#[test]
fn repo_info_cache_re_resolves_a_retargeted_symlink() {
    let first = tempfile::tempdir().unwrap();
    let second = tempfile::tempdir().unwrap();
    let parent = tempfile::tempdir().unwrap();
    let alias = parent.path().join("repository");
    let mut cache = RepoInfoCache::from(None);
    symlink(first.path(), &alias).unwrap();

    assert_eq!(
        cache.store.index.entry_path(&alias),
        first.path().canonicalize().unwrap()
    );

    fs::remove_file(&alias).unwrap();
    symlink(second.path(), &alias).unwrap();

    assert_eq!(
        cache.store.index.entry_path(&alias),
        second.path().canonicalize().unwrap()
    );
}

#[test]
fn focused_pages_retain_repo_watches_until_they_lose_focus_and_presentation() {
    let repository = test_repo::init();
    let path = PathBuf::from(PathIdentity::resolve(repository.path()));
    let loaded = RepoInfo::try_from(path.as_path()).unwrap();
    let mut app = App::new();
    app.add_plugins((TimePlugin, WatchPlugin));
    app.update();
    app.insert_non_send(GitWatch::test());
    let owner = app.world_mut().spawn(vmux_ecs::KeyboardOwner).id();
    let cache = app
        .world_mut()
        .query_filtered::<Entity, With<RepoInfoCache>>()
        .single(app.world())
        .unwrap();
    {
        let mut cache = app.world_mut().get_mut::<RepoInfoCache>(cache).unwrap();
        cache.store.entries.insert(
            path.clone(),
            RepoInfoEntryState {
                loaded: true,
                dirty: false,
                branches_dirty: false,
                watch_attempted: false,
                last_accessed: Instant::now(),
            },
        );
        cache.store.infos.insert(path.clone(), loaded);
    }
    for _ in 0..3 {
        let _ = RepoInfo::try_from((
            &mut app
                .world_mut()
                .get_mut::<RepoInfoCache>(cache)
                .unwrap()
                .store,
            owner,
            path.as_path(),
            true,
        ));
        app.update();
        assert!(
            app.world()
                .non_send::<GitWatch>()
                .repo_info_subscriptions
                .contains_key(&path)
        );
        assert!(
            app.world()
                .get::<RepoInfoCache>(cache)
                .unwrap()
                .store
                .leases
                .contains_key(&owner)
        );
    }
    app.world_mut()
        .entity_mut(owner)
        .remove::<vmux_ecs::KeyboardOwner>();
    app.update();
    assert!(
        !app.world()
            .non_send::<GitWatch>()
            .repo_info_subscriptions
            .contains_key(&path)
    );
}

#[test]
fn inactive_repo_info_entries_release_their_watch_targets() {
    let active_repo = test_repo::init();
    let stale_repo = test_repo::init();
    let active_path = PathBuf::from(PathIdentity::resolve(active_repo.path()));
    let stale_path = PathBuf::from(PathIdentity::resolve(stale_repo.path()));
    let active_info = RepoInfo::try_from(active_path.as_path()).unwrap();
    let stale_info = RepoInfo::try_from(stale_path.as_path()).unwrap();
    let stale_targets =
        GitWatchSubscription::from((stale_path.as_path(), Some(&stale_info))).targets;
    let mut app = App::new();
    app.add_systems(PostUpdate, sync_leases);
    let owner = app.world_mut().spawn(PagePresented).id();
    let mut cache = RepoInfoCache {
        store: RepoInfoStore {
            entries: HashMap::from([
                (
                    active_path.clone(),
                    RepoInfoEntryState {
                        loaded: true,
                        dirty: false,
                        branches_dirty: false,
                        watch_attempted: true,
                        last_accessed: Instant::now(),
                    },
                ),
                (
                    stale_path.clone(),
                    RepoInfoEntryState {
                        loaded: true,
                        dirty: false,
                        branches_dirty: false,
                        watch_attempted: true,
                        last_accessed: Instant::now() - RepoInfoCache::IDLE_TTL,
                    },
                ),
            ]),
            infos: HashMap::from([
                (active_path.clone(), active_info.clone()),
                (stale_path.clone(), stale_info.clone()),
            ]),
            maintenance_dirty: true,
            ..Default::default()
        },
        ..RepoInfoCache::from(None)
    };
    let _ = RepoInfo::try_from((&mut cache.store, owner, active_path.as_path(), true));
    let mut watch = GitWatch::test();
    assert!(WatchDirty::from((&mut watch, active_path.as_path(), Some(&active_info))).0);
    assert!(WatchDirty::from((&mut watch, stale_path.as_path(), Some(&stale_info))).0);
    app.insert_non_send(watch);
    let cache_entity = app.world_mut().spawn(cache).id();

    app.update();

    let cache = app.world().get::<RepoInfoCache>(cache_entity).unwrap();
    let watch = app.world().non_send::<GitWatch>();
    assert!(cache.store.entries.contains_key(&active_path));
    assert!(!cache.store.entries.contains_key(&stale_path));
    assert!(!watch.repo_info_subscriptions.contains_key(&stale_path));
    assert!(
        stale_targets
            .iter()
            .all(|target| !watch.watch_references.contains_key(target))
    );
}

#[test]
fn active_owner_watches_multiple_repositories_and_releases_them_together() {
    let first = test_repo::init();
    let second = test_repo::init();
    let first_path = PathBuf::from(PathIdentity::resolve(first.path()));
    let second_path = PathBuf::from(PathIdentity::resolve(second.path()));
    let first_info = RepoInfo::try_from(first_path.as_path()).unwrap();
    let second_info = RepoInfo::try_from(second_path.as_path()).unwrap();
    let mut app = App::new();
    app.add_systems(PostUpdate, sync_leases);
    app.insert_non_send(GitWatch::test());
    let owner = app.world_mut().spawn(PagePresented).id();
    let mut cache = RepoInfoCache {
        store: RepoInfoStore {
            entries: HashMap::from([
                (
                    first_path.clone(),
                    RepoInfoEntryState {
                        loaded: true,
                        dirty: false,
                        branches_dirty: false,
                        watch_attempted: false,
                        last_accessed: Instant::now(),
                    },
                ),
                (
                    second_path.clone(),
                    RepoInfoEntryState {
                        loaded: true,
                        dirty: false,
                        branches_dirty: false,
                        watch_attempted: false,
                        last_accessed: Instant::now(),
                    },
                ),
            ]),
            infos: HashMap::from([
                (first_path.clone(), first_info),
                (second_path.clone(), second_info),
            ]),
            maintenance_dirty: true,
            ..Default::default()
        },
        ..RepoInfoCache::from(None)
    };
    let _ = RepoInfoPathsObserved::from((
        &mut cache.store,
        owner,
        [first_path.clone(), second_path.clone()],
    ));
    app.world_mut().spawn(cache);

    app.update();
    let watch = app.world().non_send::<GitWatch>();
    assert!(watch.repo_info_subscriptions.contains_key(&first_path));
    assert!(watch.repo_info_subscriptions.contains_key(&second_path));

    app.world_mut().entity_mut(owner).remove::<PagePresented>();
    app.update();
    assert!(
        app.world()
            .non_send::<GitWatch>()
            .repo_info_subscriptions
            .is_empty()
    );
}

#[test]
fn active_owner_repository_paths_are_bounded() {
    let mut cache = RepoInfoCache::from(None);
    let owner = Entity::from_bits(1);
    let paths = iter::repeat_n(PathBuf::from("/tmp/vmux-repository-repeated"), 64).chain(
        (0..RepoInfoCache::OWNER_PATH_LIMIT + 32)
            .map(|index| PathBuf::from(format!("/tmp/vmux-repository-{index}"))),
    );

    let _ = RepoInfoPathsObserved::from((&mut cache.store, owner, paths));

    assert_eq!(
        cache.store.leases[&owner].0.len(),
        RepoInfoCache::OWNER_PATH_LIMIT
    );
    assert_eq!(cache.store.entries.len(), RepoInfoCache::OWNER_PATH_LIMIT);
}

#[test]
fn repository_info_cache_capacity_is_bounded() {
    let mut cache = RepoInfoCache::from(None);
    for index in 0..RepoInfoCache::CACHE_CAPACITY + 32 {
        let path = PathBuf::from(format!("/tmp/vmux-cache-{index}"));
        let _ = RepoInfoSnapshot::from((&mut cache.store, path.as_path())).0;
    }
    assert_eq!(cache.store.entries.len(), RepoInfoCache::CACHE_CAPACITY);
}

#[test]
fn known_repository_coalesces_nested_paths_after_discovery() {
    let repo = test_repo::init();
    let first = repo.path().join("first");
    let second = repo.path().join("second");
    fs::create_dir_all(&first).unwrap();
    fs::create_dir_all(&second).unwrap();
    let mut cache = RepoInfoCache::from(None);

    assert!(
        RepoInfoSnapshot::from((&mut cache.store, first.as_path()))
            .0
            .is_none()
    );
    let info = RepoInfo::try_from(first.as_path()).unwrap();
    let first_key = PathBuf::from(PathIdentity::resolve(&first));
    cache.store.entries.get_mut(&first_key).unwrap().loaded = true;
    cache.store.infos.insert(first_key.clone(), info.clone());
    if let Some(canonical) = cache
        .store
        .index
        .remember_repository(first_key.clone(), &info)
    {
        let _ = canonical;
        cache.store.entries.remove(&first_key);
        cache.store.infos.remove(&first_key);
    }
    assert!(
        RepoInfoSnapshot::from((&mut cache.store, second.as_path()))
            .0
            .is_none()
    );
    assert_eq!(cache.store.entries.len(), 2);

    let info = RepoInfo::try_from(second.as_path()).unwrap();
    let second_key = PathBuf::from(PathIdentity::resolve(&second));
    cache.store.entries.get_mut(&second_key).unwrap().loaded = true;
    cache.store.infos.insert(second_key.clone(), info.clone());
    if cache
        .store
        .index
        .remember_repository(second_key.clone(), &info)
        .is_some()
    {
        cache.store.entries.remove(&second_key);
        cache.store.infos.remove(&second_key);
    }

    assert_eq!(cache.store.entries.len(), 1);
    assert!(
        RepoInfoSnapshot::from((&mut cache.store, second.as_path()))
            .0
            .is_some()
    );
}

#[test]
fn nested_repository_gets_its_own_cache_entry() {
    let parent = test_repo::init();
    let nested = parent.path().join("nested");
    fs::create_dir_all(&nested).unwrap();
    test_repo::run(&nested, &["init", "-q", "-b", "main"]);
    let mut cache = RepoInfoCache::from(None);

    assert!(
        RepoInfoSnapshot::from((&mut cache.store, parent.path()))
            .0
            .is_none()
    );
    let parent_info = RepoInfo::try_from(parent.path()).unwrap();
    let parent_key = PathBuf::from(PathIdentity::resolve(parent.path()));
    if cache
        .store
        .index
        .remember_repository(parent_key.clone(), &parent_info)
        .is_some()
    {
        cache.store.entries.remove(&parent_key);
    }

    assert!(
        RepoInfoSnapshot::from((&mut cache.store, nested.as_path()))
            .0
            .is_none()
    );
    assert_eq!(cache.store.entries.len(), 2);
    assert_eq!(
        RepoInfo::try_from(nested.as_path()).unwrap().repo_root,
        nested.canonicalize().unwrap()
    );
}

#[test]
fn repo_info_cache_refreshes_only_after_invalidation() {
    let repo = test_repo::init();
    test_repo::write(repo.path(), "a.txt", "one\n");
    test_repo::run(repo.path(), &["add", "a.txt"]);
    test_repo::run(repo.path(), &["commit", "-qm", "init"]);
    let path = PathBuf::from(PathIdentity::resolve(repo.path()));
    let cache = RepoInfoCache::from(None);
    let mut app = App::new();
    app.init_resource::<Runtime>()
        .add_systems(Update, (start_loads, poll_loads).chain());
    let cache = app.world_mut().spawn(cache).id();
    let wait_for = |app: &mut App, expected| {
        for _ in 0..500 {
            let info = RepoInfoSnapshot::from((
                &mut app
                    .world_mut()
                    .get_mut::<RepoInfoCache>(cache)
                    .unwrap()
                    .store,
                path.as_path(),
            ))
            .0;
            app.update();
            if let Some(info) = info
                && info.uncommitted == expected
            {
                return info;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("repo info did not reach uncommitted={expected}");
    };

    assert_eq!(wait_for(&mut app, 0).uncommitted, 0);
    test_repo::write(repo.path(), "a.txt", "two\n");
    assert_eq!(
        RepoInfoSnapshot::from((
            &mut app
                .world_mut()
                .get_mut::<RepoInfoCache>(cache)
                .unwrap()
                .store,
            path.as_path(),
        ))
        .0
        .unwrap()
        .uncommitted,
        0
    );
    {
        let mut guard = app.world_mut().get_mut::<RepoInfoCache>(cache).unwrap();
        let entry = guard.store.entries.get_mut(&path).unwrap();
        entry.dirty = true;
        if !guard.store.pending_tasks.contains_key(&path) {
            guard.store.dirty.insert(path.clone());
        }
    }
    assert_eq!(wait_for(&mut app, 1).uncommitted, 1);
}

#[test]
fn snapshot_requests_do_not_register_watch_targets() {
    let repo = test_repo::init();
    test_repo::write(repo.path(), "a.txt", "one\n");
    test_repo::run(repo.path(), &["add", "a.txt"]);
    test_repo::run(repo.path(), &["commit", "-qm", "init"]);
    let path = PathBuf::from(PathIdentity::resolve(repo.path()));
    let cache = RepoInfoCache::from(None);
    let mut app = App::new();
    app.init_resource::<Runtime>()
        .add_systems(Update, (start_loads, poll_loads).chain())
        .add_systems(PostUpdate, sync_leases);
    app.insert_non_send(GitWatch::test());
    let cache = app.world_mut().spawn(cache).id();

    for _ in 0..500 {
        let loaded = RepoInfoSnapshot::from((
            &mut app
                .world_mut()
                .get_mut::<RepoInfoCache>(cache)
                .unwrap()
                .store,
            path.as_path(),
        ))
        .0
        .is_some();
        app.update();
        if loaded {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }

    assert!(
        RepoInfoSnapshot::from((
            &mut app
                .world_mut()
                .get_mut::<RepoInfoCache>(cache)
                .unwrap()
                .store,
            path.as_path(),
        ))
        .0
        .is_some()
    );
    assert!(
        app.world()
            .non_send::<GitWatch>()
            .repo_info_subscriptions
            .is_empty()
    );
}

#[test]
fn repo_info_cache_keeps_changes_that_arrive_during_refresh() {
    let repo = test_repo::init();
    test_repo::write(repo.path(), "a.txt", "one\n");
    test_repo::run(repo.path(), &["add", "a.txt"]);
    test_repo::run(repo.path(), &["commit", "-qm", "init"]);
    let path = PathBuf::from(PathIdentity::resolve(repo.path()));
    let stale = RepoInfo::try_from(path.as_path()).ok();
    test_repo::write(repo.path(), "a.txt", "two\n");
    let runtime = Runtime::default();
    let pending = crate::GitTask::try_from((&runtime.interactive, None, move || stale)).unwrap();
    let cache = RepoInfoCache {
        store: RepoInfoStore {
            pending: HashSet::from([path.clone()]),
            pending_tasks: HashMap::from([(path.clone(), pending)]),
            entries: HashMap::from([(
                path.clone(),
                RepoInfoEntryState {
                    loaded: false,
                    dirty: false,
                    branches_dirty: false,
                    watch_attempted: false,
                    last_accessed: Instant::now(),
                },
            )]),
            maintenance_dirty: true,
            ..Default::default()
        },
        ..RepoInfoCache::from(None)
    };
    let mut app = App::new();
    app.insert_resource(runtime)
        .add_systems(Update, (start_loads, poll_loads).chain());
    let cache = app.world_mut().spawn(cache).id();
    {
        let mut guard = app.world_mut().get_mut::<RepoInfoCache>(cache).unwrap();
        let entry = guard.store.entries.get_mut(&path).unwrap();
        entry.dirty = true;
        if !guard.store.pending_tasks.contains_key(&path) {
            guard.store.dirty.insert(path.clone());
        }
    }
    for _ in 0..500 {
        app.update();
        if RepoInfoSnapshot::from((
            &mut app
                .world_mut()
                .get_mut::<RepoInfoCache>(cache)
                .unwrap()
                .store,
            path.as_path(),
        ))
        .0
        .is_some_and(|info| info.uncommitted == 1)
        {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("repo info stayed stale after an in-flight invalidation");
}
