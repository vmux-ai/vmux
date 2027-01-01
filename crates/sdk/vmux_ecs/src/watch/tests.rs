use std::fs;
use std::mem;
use std::path::Path;
use std::slice;
use std::sync::{Arc, mpsc};
use std::task::{Wake, Waker};
use std::time::{Duration, Instant};

use crate::channel::ChannelWake;
use bevy_app::Update;
use bevy_ecs::system::RunSystemOnce;
use notify::event::{AccessKind, CreateKind, Flag, ModifyKind, RemoveKind, RenameMode};

use super::*;
use vmux_time::ClockAdvanced;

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
struct RecordedEvents(Vec<FileWatchEvent>);

#[derive(Resource, Default)]
struct RecordedReconciled(Vec<PathBuf>);

#[derive(Resource, Default)]
struct RecordedBatches(Vec<FileWatchBatch>);

fn record_events(mut events: MessageReader<FileWatchEvent>, mut recorded: ResMut<RecordedEvents>) {
    for event in events.read() {
        recorded.0.push(event.clone());
    }
}

fn record_reconciled(
    mut events: MessageReader<FileWatchReconciled>,
    mut recorded: ResMut<RecordedReconciled>,
) {
    for event in events.read() {
        recorded.0.push(event.path.clone());
    }
}

fn record_batches(
    mut batches: MessageReader<FileWatchBatch>,
    mut recorded: ResMut<RecordedBatches>,
) {
    for batch in batches.read() {
        recorded.0.push(batch.clone());
    }
}

struct WatchFixture {
    app: App,
    directory: tempfile::TempDir,
    wake: mpsc::Receiver<()>,
}

impl WatchFixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let (sender, wake) = mpsc::channel();
        let mut app = App::new();
        app.add_plugins((vmux_time::TimePlugin, FileWatchPlugin, FileWatchPlugin))
            .insert_resource(ChannelWake(Waker::from(Arc::new(TestWake(sender)))))
            .init_resource::<RecordedEvents>()
            .init_resource::<RecordedReconciled>()
            .add_systems(
                Update,
                (record_events, record_reconciled).after(FileWatchSet::Reconcile),
            );
        Self {
            app,
            directory,
            wake,
        }
    }

    fn canonical_root(&self) -> PathBuf {
        PathBuf::from(PathIdentity::resolve(self.directory.path()))
    }

    fn registered(&mut self) -> Vec<(PathBuf, WatchMode)> {
        let mut entries: Vec<_> = self
            .app
            .world_mut()
            .query::<&WatchedPaths>()
            .single(self.app.world())
            .unwrap()
            .0
            .iter()
            .map(|(path, mode)| (path.clone(), *mode))
            .collect();
        entries.sort_by(|left, right| left.0.cmp(&right.0));
        entries
    }

    fn discard_wakes(&self) {
        while self.wake.try_recv().is_ok() {}
    }

    fn wait_for_path(&mut self, expected: &Path) -> Vec<FileWatchEvent> {
        let expected = PathBuf::from(PathIdentity::resolve(expected));
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            assert!(
                !remaining.is_zero(),
                "timed out waiting for watch event on {}",
                expected.display()
            );
            let _ = self
                .wake
                .recv_timeout(remaining.min(Duration::from_millis(50)));
            self.app.update();
            let recorded = &self.app.world().resource::<RecordedEvents>().0;
            if recorded
                .iter()
                .any(|event| event.paths.iter().any(|path| path == &expected))
            {
                return recorded.clone();
            }
        }
    }
}

#[test]
fn access_events_are_ignored_before_sending() {
    let access = notify::Event::new(notify::EventKind::Access(AccessKind::Read))
        .add_path(PathBuf::from("/tmp/sample.txt"));
    assert!(FileWatchEvent::from_notify(Ok(access)).is_none());

    let create = notify::Event::new(notify::EventKind::Create(CreateKind::File))
        .add_path(PathBuf::from("/tmp/sample.txt"));
    let converted = FileWatchEvent::from_notify(Ok(create)).unwrap();
    assert_eq!(converted.kind, FileWatchEventKind::Created);
    assert!(!converted.directory_removed);
    assert!(converted.error.is_none());

    let remove = notify::Event::new(notify::EventKind::Remove(RemoveKind::Folder))
        .add_path(PathBuf::from("/tmp/removed"));
    let converted = FileWatchEvent::from_notify(Ok(remove)).unwrap();
    assert_eq!(converted.kind, FileWatchEventKind::Removed);
    assert!(converted.directory_removed);

    let rename = notify::Event::new(notify::EventKind::Modify(ModifyKind::Name(
        RenameMode::From,
    )))
    .add_path(PathBuf::from("/tmp/renamed"));
    let converted = FileWatchEvent::from_notify(Ok(rename)).unwrap();
    assert_eq!(converted.kind, FileWatchEventKind::Renamed);
    assert!(converted.directory_removed);
}

#[test]
fn shared_watches_reference_count_and_upgrade_or_downgrade_mode() {
    let mut fixture = WatchFixture::new();
    let root = fixture.canonical_root();

    let first = fixture
        .app
        .world_mut()
        .spawn(FileWatch::non_recursive(&root))
        .id();
    fixture.app.update();
    assert!(fixture.app.world().get::<Watching>(first).is_some());
    assert_eq!(
        fixture.registered(),
        [(root.clone(), WatchMode::NonRecursive)]
    );
    assert_eq!(
        fixture.app.world().resource::<RecordedReconciled>().0,
        slice::from_ref(&root)
    );

    let second = fixture
        .app
        .world_mut()
        .spawn(FileWatch::recursive(&root))
        .id();
    fixture.app.update();
    assert!(fixture.app.world().get::<Watching>(second).is_some());
    assert_eq!(fixture.registered(), [(root.clone(), WatchMode::Recursive)]);

    fixture.app.world_mut().despawn(second);
    fixture.app.update();
    assert_eq!(
        fixture.registered(),
        [(root.clone(), WatchMode::NonRecursive)]
    );

    fixture
        .app
        .world_mut()
        .entity_mut(first)
        .remove::<FileWatch>();
    fixture.app.update();
    assert!(fixture.app.world().get::<Watching>(first).is_none());
    assert!(fixture.registered().is_empty());
}

#[test]
fn missing_path_records_watch_error_and_reconciles_once_created() {
    let mut fixture = WatchFixture::new();
    let missing = fixture.directory.path().join("later");
    let entity = fixture
        .app
        .world_mut()
        .spawn(FileWatch::non_recursive(&missing))
        .id();
    fixture.app.update();
    assert!(fixture.app.world().get::<Watching>(entity).is_none());
    let error = fixture.app.world().get::<WatchError>(entity).unwrap();
    assert!(!error.0.is_empty());

    fs::create_dir(&missing).unwrap();
    fixture.app.update();
    assert!(fixture.app.world().get::<Watching>(entity).is_some());
    assert!(fixture.app.world().get::<WatchError>(entity).is_none());
    let expected = PathBuf::from(PathIdentity::resolve(&missing));
    assert_eq!(
        fixture.app.world().resource::<RecordedReconciled>().0,
        [expected]
    );
}

#[test]
fn directory_removed_event_resets_and_reconciles_active_watch() {
    let mut fixture = WatchFixture::new();
    let root = fixture.canonical_root();
    let entity = fixture
        .app
        .world_mut()
        .spawn(FileWatch::non_recursive(&root))
        .id();
    fixture.app.update();
    fixture
        .app
        .world_mut()
        .resource_mut::<RecordedReconciled>()
        .0
        .clear();

    fixture
        .app
        .world_mut()
        .write_message(FileWatchEvent::directory_removed(vec![root.clone()]));
    fixture.app.update();

    assert!(fixture.app.world().get::<Watching>(entity).is_some());
    assert!(fixture.app.world().get::<WatchReset>(entity).is_none());
    assert_eq!(
        fixture.app.world().resource::<RecordedReconciled>().0,
        [root]
    );
}

#[test]
fn native_filesystem_changes_deliver_events_and_wake_the_channel() {
    let mut fixture = WatchFixture::new();
    let root = fixture.canonical_root();
    let entity = fixture
        .app
        .world_mut()
        .spawn(FileWatch::non_recursive(&root))
        .id();
    fixture.app.update();
    assert!(fixture.app.world().get::<Watching>(entity).is_some());
    fixture.discard_wakes();

    let file = fixture.directory.path().join("hello.txt");
    fs::write(&file, "v1\n").unwrap();
    let events = fixture.wait_for_path(&file);
    assert!(!events.is_empty());

    fixture
        .app
        .world_mut()
        .resource_mut::<RecordedEvents>()
        .0
        .clear();
    fixture.discard_wakes();
    fs::write(&file, "v2\n").unwrap();
    let events = fixture.wait_for_path(&file);
    assert!(!events.is_empty());

    fixture
        .app
        .world_mut()
        .resource_mut::<RecordedEvents>()
        .0
        .clear();
    fixture.discard_wakes();
    fs::remove_file(&file).unwrap();
    let events = fixture.wait_for_path(&file);
    assert!(!events.is_empty());

    fixture.app.world_mut().despawn(entity);
    fixture.app.update();
    assert!(fixture.registered().is_empty());
}

#[test]
fn rescan_flag_populates_need_rescan_and_emits_reconciled() {
    let notify_event = notify::Event::new(notify::EventKind::Other).set_flag(Flag::Rescan);
    let mapped = FileWatchEvent::from_notify(Ok(notify_event)).expect("rescan event");
    assert!(mapped.need_rescan);
    assert_eq!(mapped.kind, FileWatchEventKind::Other);

    let mut fixture = WatchFixture::new();
    let root = fixture.canonical_root();
    let entity = fixture
        .app
        .world_mut()
        .spawn(FileWatch::non_recursive(&root))
        .id();
    fixture.app.update();
    assert!(fixture.app.world().get::<Watching>(entity).is_some());
    fixture
        .app
        .world_mut()
        .resource_mut::<RecordedReconciled>()
        .0
        .clear();

    fixture
        .app
        .world_mut()
        .write_message(FileWatchEvent::rescan(Vec::new()));
    fixture.app.update();

    assert_eq!(
        fixture.app.world().resource::<RecordedReconciled>().0,
        [root]
    );
}

struct FakeWatchFixture {
    app: App,
    clock: Clock,
    directory: tempfile::TempDir,
}

impl FakeWatchFixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let clock = Clock::from((Instant::now(), 1_700_000_000_000));
        let mut app = App::new();
        app.insert_resource(clock.clone())
            .add_plugins((vmux_time::TimePlugin, FileWatchPlugin))
            .init_resource::<RecordedBatches>()
            .init_resource::<RecordedReconciled>()
            .add_systems(
                Update,
                (record_batches, record_reconciled).after(FileWatchSet::Reconcile),
            );
        Self {
            app,
            clock,
            directory,
        }
    }

    fn canonical_root(&self) -> PathBuf {
        PathBuf::from(PathIdentity::resolve(self.directory.path()))
    }

    fn take_batches(&mut self) -> Vec<FileWatchBatch> {
        mem::take(&mut self.app.world_mut().resource_mut::<RecordedBatches>().0)
    }
}

#[test]
fn self_write_suppression_blocks_within_ttl_and_delivers_after_expiry() {
    let mut fixture = FakeWatchFixture::new();
    let root = fixture.canonical_root();
    let file = root.join("config.ron");
    let other = root.join("other.ron");
    let watcher = fixture
        .app
        .world_mut()
        .spawn(FileWatch::non_recursive(&root))
        .id();
    fixture.app.update();

    fixture.app.world_mut().write_message(SuppressWatchPath {
        ttl: Duration::from_secs(2),
        ..SuppressWatchPath::from(&file)
    });
    fixture
        .app
        .world_mut()
        .write_message(FileWatchEvent::changed(
            vec![file.clone(), other.clone()],
            FileWatchEventKind::Modified,
        ));
    fixture.app.update();

    let batches = fixture.take_batches();
    assert_eq!(batches.len(), 1);
    assert_eq!(batches[0].watcher, watcher);
    assert_eq!(batches[0].changes, [(other, FileWatchEventKind::Modified)]);

    let _ = ClockAdvanced::from((&*fixture.clock, Duration::from_millis(1_999)));
    fixture
        .app
        .world_mut()
        .write_message(FileWatchEvent::changed(
            vec![file.clone()],
            FileWatchEventKind::Modified,
        ));
    fixture.app.update();
    assert!(fixture.take_batches().is_empty());

    let _ = ClockAdvanced::from((&*fixture.clock, Duration::from_millis(1)));
    fixture
        .app
        .world_mut()
        .write_message(FileWatchEvent::changed(
            vec![file.clone()],
            FileWatchEventKind::Modified,
        ));
    fixture.app.update();

    let batches = fixture.take_batches();
    assert_eq!(batches.len(), 1);
    assert_eq!(batches[0].changes, [(file, FileWatchEventKind::Modified)]);
}

#[test]
fn content_hash_suppression_passes_external_edits_and_deletions_before_ttl() {
    let mut fixture = FakeWatchFixture::new();
    let root = fixture.canonical_root();
    let file = root.join("flags.json");
    fs::write(&file, b"{\"flag\":true}").unwrap();
    let watcher = fixture
        .app
        .world_mut()
        .spawn((
            FileWatch::non_recursive(&root),
            WatchTargetFile::from(&file),
        ))
        .id();
    fixture.app.update();

    fixture.app.world_mut().write_message(SuppressWatchPath {
        ttl: Duration::from_secs(5),
        content_hash: Some(WatchContentHash::from(b"{\"flag\":true}".as_slice())),
        ..SuppressWatchPath::from(&file)
    });
    fixture
        .app
        .world_mut()
        .write_message(FileWatchEvent::changed(
            vec![file.clone()],
            FileWatchEventKind::Modified,
        ));
    fixture.app.update();
    assert!(fixture.take_batches().is_empty());

    let _ = ClockAdvanced::from((&*fixture.clock, Duration::from_millis(50)));
    fs::write(&file, b"{\"flag\":false}").unwrap();
    fixture
        .app
        .world_mut()
        .write_message(FileWatchEvent::changed(
            vec![file.clone()],
            FileWatchEventKind::Modified,
        ));
    fixture.app.update();
    let batches = fixture.take_batches();
    assert_eq!(batches.len(), 1);
    assert_eq!(batches[0].watcher, watcher);
    assert_eq!(
        batches[0].changes,
        [(file.clone(), FileWatchEventKind::Modified)]
    );

    fixture.app.world_mut().write_message(SuppressWatchPath {
        ttl: Duration::from_secs(5),
        content_hash: Some(WatchContentHash::from(b"{\"flag\":false}".as_slice())),
        ..SuppressWatchPath::from(&file)
    });
    fixture.app.update();
    fs::remove_file(&file).unwrap();
    fixture
        .app
        .world_mut()
        .write_message(FileWatchEvent::changed(
            vec![file.clone()],
            FileWatchEventKind::Removed,
        ));
    fixture.app.update();
    let batches = fixture.take_batches();
    assert_eq!(batches.len(), 1);
    assert_eq!(batches[0].changes, [(file, FileWatchEventKind::Removed)]);
}

#[test]
fn author_scoped_suppression_isolates_author_watcher_and_exposes_query() {
    let mut fixture = FakeWatchFixture::new();
    let root = fixture.canonical_root();
    let file = root.join("doc.md");
    let author_watcher = fixture
        .app
        .world_mut()
        .spawn(FileWatch::non_recursive(&root))
        .id();
    let other_watcher = fixture
        .app
        .world_mut()
        .spawn(FileWatch::non_recursive(&root))
        .id();
    fixture.app.update();

    fixture.app.world_mut().trigger(SuppressWatchPath {
        ttl: Duration::from_secs(2),
        author: Some(author_watcher),
        ..SuppressWatchPath::from(&file)
    });
    fixture
        .app
        .world_mut()
        .write_message(FileWatchEvent::changed(
            vec![file.clone()],
            FileWatchEventKind::Modified,
        ));
    fixture.app.update();

    let batches = fixture.take_batches();
    assert_eq!(batches.len(), 1);
    assert_eq!(batches[0].watcher, other_watcher);

    let check_path = PathBuf::from(PathIdentity::resolve(&file));
    let (for_author, for_other) = fixture
        .app
        .world_mut()
        .run_system_once(
            move |clock: Option<Res<Clock>>, suppressions: Query<&WatchSuppression>| {
                let is_suppressed_for = |viewer: Entity| {
                    clock.as_deref().is_some_and(|clock| {
                        let now = Instant::from(clock);
                        suppressions.iter().any(|entry| {
                            entry.path == check_path
                                && entry.expires_at > now
                                && (entry.author.is_none() || entry.author == Some(viewer))
                        })
                    })
                };
                (
                    is_suppressed_for(author_watcher),
                    is_suppressed_for(other_watcher),
                )
            },
        )
        .unwrap();
    assert!(for_author);
    assert!(!for_other);
}

#[test]
fn atomic_save_renames_normalize_to_single_target_modification_without_temp_noise() {
    let mut fixture = FakeWatchFixture::new();
    let root = fixture.canonical_root();
    let target = root.join("settings.ron");
    let paired_tmp = root.join(".tmpAb12Cd");
    let staged_tmp = root.join(".settings.ron.4242.0.tmp");
    let watcher = fixture
        .app
        .world_mut()
        .spawn(FileWatch::non_recursive(&root))
        .id();
    fixture.app.update();
    fixture
        .app
        .world_mut()
        .resource_mut::<RecordedReconciled>()
        .0
        .clear();

    fixture.app.world_mut().write_message(FileWatchEvent {
        paths: vec![paired_tmp, target.clone()],
        kind: FileWatchEventKind::Renamed,
        directory_removed: true,
        need_rescan: false,
        error: None,
    });
    fixture.app.update();

    let batches = fixture.take_batches();
    assert_eq!(batches.len(), 1);
    assert_eq!(batches[0].watcher, watcher);
    assert_eq!(
        batches[0].changes,
        [(target.clone(), FileWatchEventKind::Modified)]
    );
    assert!(
        fixture
            .app
            .world()
            .resource::<RecordedReconciled>()
            .0
            .is_empty()
    );

    fixture
        .app
        .world_mut()
        .write_message(FileWatchEvent::changed(
            vec![staged_tmp.clone()],
            FileWatchEventKind::Created,
        ));
    fixture
        .app
        .world_mut()
        .write_message(FileWatchEvent::changed(
            vec![staged_tmp.clone()],
            FileWatchEventKind::Modified,
        ));
    fixture
        .app
        .world_mut()
        .write_message(FileWatchEvent::changed(
            vec![target.clone()],
            FileWatchEventKind::Renamed,
        ));
    fixture
        .app
        .world_mut()
        .write_message(FileWatchEvent::changed(
            vec![staged_tmp],
            FileWatchEventKind::Removed,
        ));
    fixture.app.update();

    let batches = fixture.take_batches();
    assert_eq!(batches.len(), 1);
    assert_eq!(
        batches[0].changes,
        [(target.clone(), FileWatchEventKind::Modified)]
    );

    let first = root.join("old.md");
    let second = root.join("new.md");
    fixture
        .app
        .world_mut()
        .write_message(FileWatchEvent::changed(
            vec![first.clone(), second.clone()],
            FileWatchEventKind::Renamed,
        ));
    fixture.app.update();
    let batches = fixture.take_batches();
    assert_eq!(batches.len(), 1);
    assert_eq!(
        batches[0].changes,
        [
            (second, FileWatchEventKind::Renamed),
            (first, FileWatchEventKind::Renamed),
        ]
    );

    fixture.app.world_mut().write_message(SuppressWatchPath {
        ttl: Duration::from_secs(2),
        ..SuppressWatchPath::from(&target)
    });
    fixture
        .app
        .world_mut()
        .write_message(FileWatchEvent::changed(
            vec![root.join(".tmpZy98Xw"), target],
            FileWatchEventKind::Renamed,
        ));
    fixture.app.update();
    assert!(fixture.take_batches().is_empty());
}

#[test]
fn coalesce_collapses_bursts_respects_max_latency_and_handles_overflow() {
    let mut fixture = FakeWatchFixture::new();
    let root = fixture.canonical_root();
    let watcher = fixture
        .app
        .world_mut()
        .spawn((
            FileWatch::recursive(&root),
            WatchCoalesce::new(Duration::from_millis(300))
                .with_max_latency(Duration::from_millis(700))
                .with_max_paths(3),
        ))
        .id();
    fixture.app.update();

    let a = root.join("a.rs");
    let b = root.join("b.rs");
    fixture
        .app
        .world_mut()
        .write_message(FileWatchEvent::changed(
            vec![a.clone()],
            FileWatchEventKind::Created,
        ));
    fixture.app.update();
    assert!(fixture.take_batches().is_empty());

    let _ = ClockAdvanced::from((&*fixture.clock, Duration::from_millis(200)));
    fixture
        .app
        .world_mut()
        .write_message(FileWatchEvent::changed(
            vec![b.clone(), a.clone()],
            FileWatchEventKind::Modified,
        ));
    fixture.app.update();
    assert!(fixture.take_batches().is_empty());

    let _ = ClockAdvanced::from((&*fixture.clock, Duration::from_millis(250)));
    fixture
        .app
        .world_mut()
        .write_message(FileWatchEvent::changed(
            vec![a.clone()],
            FileWatchEventKind::Modified,
        ));
    fixture.app.update();
    assert!(fixture.take_batches().is_empty());

    let _ = ClockAdvanced::from((&*fixture.clock, Duration::from_millis(250)));
    fixture.app.update();
    let batches = fixture.take_batches();
    assert_eq!(batches.len(), 1);
    assert_eq!(batches[0].watcher, watcher);
    assert!(!batches[0].overflow);
    assert_eq!(
        batches[0].changes,
        [
            (a, FileWatchEventKind::Modified),
            (b, FileWatchEventKind::Modified),
        ]
    );

    for index in 0..4 {
        fixture
            .app
            .world_mut()
            .write_message(FileWatchEvent::changed(
                vec![root.join(format!("file_{index}.rs"))],
                FileWatchEventKind::Modified,
            ));
    }
    fixture.app.update();
    assert!(fixture.take_batches().is_empty());

    let _ = ClockAdvanced::from((&*fixture.clock, Duration::from_millis(300)));
    fixture.app.update();
    let batches = fixture.take_batches();
    assert_eq!(batches.len(), 1);
    assert_eq!(batches[0].watcher, watcher);
    assert!(batches[0].overflow);
    assert!(batches[0].changes.is_empty());
}

#[test]
fn multi_watcher_isolation_keeps_directories_targets_and_coalesce_windows_separate() {
    let mut fixture = FakeWatchFixture::new();
    let root = fixture.canonical_root();
    let dir_a = root.join("a");
    let dir_b = root.join("b");

    let file_a1 = dir_a.join("one.ron");
    let file_a2 = dir_a.join("two.ron");
    let file_b = dir_b.join("other.ron");

    let watch_a1 = fixture
        .app
        .world_mut()
        .spawn((
            FileWatch::non_recursive(&dir_a),
            WatchTargetFile::from(&file_a1),
            WatchCoalesce::new(Duration::from_millis(200)),
        ))
        .id();
    let watch_a2 = fixture
        .app
        .world_mut()
        .spawn((
            FileWatch::non_recursive(&dir_a),
            WatchTargetFile::from(&file_a2),
        ))
        .id();
    let watch_b = fixture
        .app
        .world_mut()
        .spawn((
            FileWatch::recursive(&dir_b),
            WatchCoalesce::new(Duration::from_millis(500)),
        ))
        .id();
    fixture.app.update();

    fixture
        .app
        .world_mut()
        .write_message(FileWatchEvent::changed(
            vec![file_a1.clone(), file_a2.clone(), file_b.clone()],
            FileWatchEventKind::Modified,
        ));
    fixture.app.update();

    let immediate = fixture.take_batches();
    assert_eq!(immediate.len(), 1);
    assert_eq!(immediate[0].watcher, watch_a2);
    assert_eq!(
        immediate[0].changes,
        [(file_a2, FileWatchEventKind::Modified)]
    );

    let _ = ClockAdvanced::from((&*fixture.clock, Duration::from_millis(200)));
    fixture.app.update();
    let after_200 = fixture.take_batches();
    assert_eq!(after_200.len(), 1);
    assert_eq!(after_200[0].watcher, watch_a1);
    assert_eq!(
        after_200[0].changes,
        [(file_a1, FileWatchEventKind::Modified)]
    );

    let _ = ClockAdvanced::from((&*fixture.clock, Duration::from_millis(300)));
    fixture.app.update();
    let after_500 = fixture.take_batches();
    assert_eq!(after_500.len(), 1);
    assert_eq!(after_500[0].watcher, watch_b);
    assert_eq!(
        after_500[0].changes,
        [(file_b, FileWatchEventKind::Modified)]
    );
}
