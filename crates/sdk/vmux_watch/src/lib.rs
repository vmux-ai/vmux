use std::path::PathBuf;

#[cfg(test)]
use bevy_app::App;
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;
use runtime::WatchRuntimePlugin;
#[cfg(test)]
use runtime::WatchedPaths;
use vmux_path::PathIdentity;

mod driver;
mod runtime;

#[vmux_macro::plugin(requires(WatchRuntimePlugin), non_unique)]
pub struct FileWatchPlugin;

#[vmux_macro::system_set]
pub enum FileWatchSet {
    Receive,
    Reconcile,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WatchMode {
    NonRecursive,
    Recursive,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
#[component(on_remove = clear_state)]
pub struct FileWatch {
    pub path: PathBuf,
    pub mode: WatchMode,
}

impl FileWatch {
    pub fn recursive(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            mode: WatchMode::Recursive,
        }
    }

    pub fn non_recursive(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            mode: WatchMode::NonRecursive,
        }
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Watching;

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct WatchError(pub String);

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WatchReset;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FileWatchEventKind {
    Created,
    Modified,
    Removed,
    Renamed,
    Other,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct FileWatchEvent {
    pub paths: Vec<PathBuf>,
    pub kind: FileWatchEventKind,
    pub directory_removed: bool,
    pub need_rescan: bool,
    pub error: Option<String>,
}

impl FileWatchEvent {
    pub fn changed(paths: Vec<PathBuf>, kind: FileWatchEventKind) -> Self {
        Self {
            paths,
            kind,
            directory_removed: false,
            need_rescan: false,
            error: None,
        }
    }

    pub fn directory_removed(paths: Vec<PathBuf>) -> Self {
        Self {
            paths,
            kind: FileWatchEventKind::Removed,
            directory_removed: true,
            need_rescan: false,
            error: None,
        }
    }

    pub fn rescan(paths: Vec<PathBuf>) -> Self {
        Self {
            paths,
            kind: FileWatchEventKind::Other,
            directory_removed: false,
            need_rescan: true,
            error: None,
        }
    }

    pub fn error(message: impl Into<String>) -> Self {
        Self {
            paths: Vec::new(),
            kind: FileWatchEventKind::Other,
            directory_removed: false,
            need_rescan: false,
            error: Some(message.into()),
        }
    }

    pub(crate) fn from_notify(result: notify::Result<notify::Event>) -> Option<Self> {
        match result {
            Ok(event) if matches!(event.kind, notify::EventKind::Access(_)) => None,
            Ok(event) => {
                let need_rescan = event.need_rescan();
                let kind = match event.kind {
                    notify::EventKind::Create(_) => FileWatchEventKind::Created,
                    notify::EventKind::Modify(notify::event::ModifyKind::Name(_)) => {
                        FileWatchEventKind::Renamed
                    }
                    notify::EventKind::Modify(_) => FileWatchEventKind::Modified,
                    notify::EventKind::Remove(_) => FileWatchEventKind::Removed,
                    notify::EventKind::Any
                    | notify::EventKind::Other
                    | notify::EventKind::Access(_) => FileWatchEventKind::Other,
                };
                let directory_removed = matches!(
                    event.kind,
                    notify::EventKind::Remove(_)
                        | notify::EventKind::Modify(notify::event::ModifyKind::Name(
                            notify::event::RenameMode::From
                                | notify::event::RenameMode::Both
                                | notify::event::RenameMode::Any
                        ))
                );
                let paths = event
                    .paths
                    .into_iter()
                    .map(|path| PathIdentity::resolve(path).into_path_buf())
                    .collect();
                Some(Self {
                    paths,
                    kind,
                    directory_removed,
                    need_rescan,
                    error: None,
                })
            }
            Err(error) => Some(Self::error(error.to_string())),
        }
    }
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct FileWatchReconciled {
    pub path: PathBuf,
}

fn clear_state(mut world: DeferredWorld, context: HookContext) {
    world
        .commands()
        .entity(context.entity)
        .try_remove::<(Watching, WatchError, WatchReset)>();
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::{Arc, mpsc};
    use std::task::{Wake, Waker};
    use std::time::{Duration, Instant};

    use bevy_app::Update;
    use vmux_channel::ChannelWake;

    use super::*;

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

    fn record_events(
        mut events: MessageReader<FileWatchEvent>,
        mut recorded: ResMut<RecordedEvents>,
    ) {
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
            app.add_plugins((FileWatchPlugin, FileWatchPlugin))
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
            PathIdentity::resolve(self.directory.path()).into_path_buf()
        }

        fn registered(&self) -> Vec<(PathBuf, WatchMode)> {
            let mut entries: Vec<_> = self
                .app
                .world()
                .resource::<WatchedPaths>()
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
            let expected = PathIdentity::resolve(expected).into_path_buf();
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
        let access = notify::Event::new(notify::EventKind::Access(notify::event::AccessKind::Read))
            .add_path(PathBuf::from("/tmp/sample.txt"));
        assert!(FileWatchEvent::from_notify(Ok(access)).is_none());

        let create = notify::Event::new(notify::EventKind::Create(notify::event::CreateKind::File))
            .add_path(PathBuf::from("/tmp/sample.txt"));
        let converted = FileWatchEvent::from_notify(Ok(create)).unwrap();
        assert_eq!(converted.kind, FileWatchEventKind::Created);
        assert!(!converted.directory_removed);
        assert!(converted.error.is_none());

        let remove =
            notify::Event::new(notify::EventKind::Remove(notify::event::RemoveKind::Folder))
                .add_path(PathBuf::from("/tmp/removed"));
        let converted = FileWatchEvent::from_notify(Ok(remove)).unwrap();
        assert_eq!(converted.kind, FileWatchEventKind::Removed);
        assert!(converted.directory_removed);

        let rename = notify::Event::new(notify::EventKind::Modify(
            notify::event::ModifyKind::Name(notify::event::RenameMode::From),
        ))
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
            std::slice::from_ref(&root)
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

        std::fs::create_dir(&missing).unwrap();
        fixture.app.update();
        assert!(fixture.app.world().get::<Watching>(entity).is_some());
        assert!(fixture.app.world().get::<WatchError>(entity).is_none());
        let expected = PathIdentity::resolve(&missing).into_path_buf();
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
        std::fs::write(&file, "v1\n").unwrap();
        let events = fixture.wait_for_path(&file);
        assert!(!events.is_empty());

        fixture
            .app
            .world_mut()
            .resource_mut::<RecordedEvents>()
            .0
            .clear();
        fixture.discard_wakes();
        std::fs::write(&file, "v2\n").unwrap();
        let events = fixture.wait_for_path(&file);
        assert!(!events.is_empty());

        fixture
            .app
            .world_mut()
            .resource_mut::<RecordedEvents>()
            .0
            .clear();
        fixture.discard_wakes();
        std::fs::remove_file(&file).unwrap();
        let events = fixture.wait_for_path(&file);
        assert!(!events.is_empty());

        fixture.app.world_mut().despawn(entity);
        fixture.app.update();
        assert!(fixture.registered().is_empty());
    }

    #[test]
    fn rescan_flag_populates_need_rescan_and_emits_reconciled() {
        let notify_event =
            notify::Event::new(notify::EventKind::Other).set_flag(notify::event::Flag::Rescan);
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
}
