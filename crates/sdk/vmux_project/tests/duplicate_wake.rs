#![cfg(all(unix, feature = "filesystem"))]

use std::fs;
use std::os::unix::fs::symlink;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{Wake, Waker};

use bevy_app::App;
use vmux_ecs::time::TimePlugin;
use vmux_project::filesystem::{FileWake, FilesystemPlugin};
use vmux_project::{Error, LoadError, ProjectPlugin, Root};

struct CountWake(AtomicUsize);

impl Wake for CountWake {
    fn wake(self: Arc<Self>) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn duplicate_canonical_root_rejection_signals_file_wake_for_next_reactive_frame() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real");
    fs::create_dir_all(&real).unwrap();
    let alias = dir.path().join("alias");
    symlink(&real, &alias).unwrap();

    let wakes = Arc::new(CountWake(AtomicUsize::new(0)));
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::OperationPlugin,
        ProjectPlugin,
        FilesystemPlugin,
    ))
    .insert_resource(FileWake(Waker::from(Arc::clone(&wakes))));

    app.world_mut().spawn(Root(real));
    app.update();
    wakes.0.store(0, Ordering::SeqCst);

    let duplicate = app.world_mut().spawn(Root(alias)).id();
    app.update();
    assert!(
        wakes.0.load(Ordering::SeqCst) > 0,
        "duplicate root rejection must signal FileWake"
    );

    app.update();
    assert_eq!(
        app.world().get::<LoadError>(duplicate).map(|err| &err.0),
        Some(&Error::Duplicate)
    );
}
