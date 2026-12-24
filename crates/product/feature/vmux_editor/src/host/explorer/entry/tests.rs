use super::*;
use crate::host::editor::FileView;
use crate::host::explorer::{ExplorerState, ExplorerTree, ExplorerTreeDirty, UsesExplorerTree};
use bevy_cef::prelude::Browsers;
use bevy_tasks::{IoTaskPool, futures_lite::future};
use std::path::Path;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};
use vmux_ecs::{OperationBundle, OperationRetained, OperationState, OperationTarget, Order};
use vmux_knowledge::KnowledgeIndex;

struct RenameFixture {
    directory: vmux_test::TestTempDir,
    app: App,
    view: Entity,
    operation: Entity,
    release: Option<Arc<AtomicBool>>,
}

impl RenameFixture {
    fn new(destination_exists: bool) -> Self {
        let directory = vmux_test::TestTempDir::new("vmux-ed-ost-explorer-entry-tests").unwrap();
        let root = directory.path().canonicalize().unwrap();
        let old = root.join("alpha.md");
        std::fs::write(&old, "# Alpha\n").unwrap();
        std::fs::write(root.join("source.md"), "See [[Alpha|the note]].\n").unwrap();
        if destination_exists {
            std::fs::write(root.join("renamed.md"), "# Existing\n").unwrap();
        }
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            bevy_time::TimePlugin,
            vmux_ecs::OperationPlugin,
        ))
        .insert_non_send(Browsers::default())
        .add_plugins((vmux_knowledge::KnowledgeGraphPlugin, ExplorerEntryPlugin));
        let view = app.world_mut().spawn_empty().id();
        let operation = app
            .world_mut()
            .spawn((
                OperationBundle::try_new("file.rename").unwrap().running(),
                OperationTarget::new(view),
                OperationRetained,
                RenamePending {
                    root: root.clone(),
                    old,
                    parent: root.clone(),
                    name: "renamed.md".to_string(),
                },
            ))
            .id();
        app.world_mut().flush();
        let release = Arc::new(AtomicBool::new(false));
        let resume = release.clone();
        let (started, ready) = mpsc::channel();
        let task = IoTaskPool::get().spawn(async move {
            started.send(()).unwrap();
            while !resume.load(Ordering::Acquire) {
                future::yield_now().await;
            }
            RawSnapshot::capture(&root).map_err(|error| error.to_string())
        });
        ready.recv_timeout(Duration::from_secs(2)).unwrap();
        app.world_mut()
            .entity_mut(operation)
            .insert(KnowledgeSourceTask(task));
        Self {
            directory,
            app,
            view,
            operation,
            release: Some(release),
        }
    }

    fn release(&mut self) {
        if let Some(release) = self.release.take() {
            release.store(true, Ordering::Release);
        }
    }

    fn finish(&mut self) -> OperationState {
        self.release();
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            self.app.update();
            let state = self
                .app
                .world()
                .get::<OperationState>(self.operation)
                .unwrap()
                .clone();
            if !matches!(state, OperationState::Pending | OperationState::Running) {
                return state;
            }
            assert!(
                Instant::now() < deadline,
                "accepted rename must drain and finish"
            );
            std::thread::yield_now();
        }
    }
}

impl Drop for RenameFixture {
    fn drop(&mut self) {
        self.release();
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline
            && (self
                .app
                .world()
                .get::<KnowledgeSourceTask>(self.operation)
                .is_some()
                || self
                    .app
                    .world()
                    .get::<ExplorerRenameTask>(self.operation)
                    .is_some()
                || self
                    .app
                    .world()
                    .get::<KnowledgeIndex>(self.operation)
                    .is_some())
        {
            self.app.update();
            std::thread::yield_now();
        }
    }
}

#[test]
fn accepted_knowledge_rename_keeps_its_io_after_the_view_is_removed() {
    let mut fixture = RenameFixture::new(false);
    fixture.app.world_mut().despawn(fixture.view);
    fixture.app.update();
    assert!(
        fixture
            .app
            .world()
            .get::<KnowledgeSourceTask>(fixture.operation)
            .is_some()
    );
    assert_eq!(fixture.finish(), OperationState::Succeeded);
    assert!(!fixture.directory.path().join("alpha.md").exists());
    assert!(fixture.directory.path().join("renamed.md").exists());
    assert_eq!(
        std::fs::read_to_string(fixture.directory.path().join("source.md")).unwrap(),
        "See [[renamed|the note]].\n"
    );
    assert!(
        fixture
            .app
            .world()
            .get::<KnowledgeIndex>(fixture.operation)
            .is_none()
    );
    assert!(
        fixture
            .app
            .world()
            .get::<ExplorerRenameTask>(fixture.operation)
            .is_none()
    );
}

#[test]
fn failed_filesystem_rename_does_not_start_planned_knowledge_rewrites() {
    let mut fixture = RenameFixture::new(true);
    assert_eq!(fixture.finish(), OperationState::Failed);
    assert!(fixture.directory.path().join("alpha.md").exists());
    assert_eq!(
        std::fs::read_to_string(fixture.directory.path().join("renamed.md")).unwrap(),
        "# Existing\n"
    );
    assert_eq!(
        std::fs::read_to_string(fixture.directory.path().join("source.md")).unwrap(),
        "See [[Alpha|the note]].\n"
    );
    assert!(
        fixture
            .app
            .world()
            .get::<KnowledgeIndex>(fixture.operation)
            .is_none()
    );
}
struct QueuedRenames {
    directory: vmux_test::TestTempDir,
    app: App,
}

impl QueuedRenames {
    fn new() -> Self {
        let directory = vmux_test::TestTempDir::new("vmux-ed-ost-explorer-entry-tests").unwrap();
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            bevy_time::TimePlugin,
            vmux_ecs::OperationPlugin,
        ))
        .insert_non_send(Browsers::default())
        .add_plugins((vmux_knowledge::KnowledgeGraphPlugin, ExplorerEntryPlugin));
        app.world_mut().flush();
        Self { directory, app }
    }

    fn vault(&self, name: &str) -> PathBuf {
        let root = self.directory.path().join(name);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("a.md"), "# A\n").unwrap();
        std::fs::write(root.join("b.md"), "# B\n").unwrap();
        std::fs::write(root.join("source.md"), "See [[a]] [[b]].\n").unwrap();
        root.canonicalize().unwrap()
    }

    fn queue(&mut self, root: &Path, old: &str, new: &str, order: u32) -> Entity {
        self.app
            .world_mut()
            .spawn((
                OperationBundle::try_new("file.rename").unwrap().running(),
                OperationRetained,
                Order(order),
                RenamePending {
                    root: root.to_path_buf(),
                    old: root.join(old),
                    parent: root.to_path_buf(),
                    name: new.to_string(),
                },
                VaultRenameRoot(root.to_path_buf()),
                CapturePending,
            ))
            .id()
    }

    fn finish(&mut self, operation: Entity) {
        let deadline = Instant::now() + Duration::from_secs(3);
        while matches!(
            self.app.world().get::<OperationState>(operation),
            Some(OperationState::Pending | OperationState::Running)
        ) {
            assert!(Instant::now() < deadline, "queued rename must finish");
            self.app.update();
            std::thread::yield_now();
        }
        assert_eq!(
            self.app.world().get::<OperationState>(operation),
            Some(&OperationState::Succeeded)
        );
    }
}

#[test]
fn same_vault_renames_capture_the_previous_operations_completed_rewrites() {
    let mut fixture = QueuedRenames::new();
    let root = fixture.vault("vault");
    let first = fixture.queue(&root, "a.md", "renamed-a.md", 1);
    let second = fixture.queue(&root, "b.md", "renamed-b.md", 2);
    fixture.finish(second);
    fixture.finish(first);
    assert_eq!(
        std::fs::read_to_string(root.join("source.md")).unwrap(),
        "See [[renamed-a]] [[renamed-b]].\n"
    );
    assert!(
        fixture
            .app
            .world()
            .get::<OperationRetained>(first)
            .is_none()
    );
    assert!(
        fixture
            .app
            .world()
            .get::<OperationRetained>(second)
            .is_none()
    );
}

#[test]
fn different_vaults_progress_while_another_capture_is_pending() {
    let mut fixture = QueuedRenames::new();
    let first_root = fixture.vault("first");
    let second_root = fixture.vault("second");
    let first = fixture.queue(&first_root, "a.md", "renamed-a.md", 1);
    fixture
        .app
        .world_mut()
        .entity_mut(first)
        .remove::<CapturePending>()
        .insert(VaultRenameActive);
    let release = Arc::new(AtomicBool::new(false));
    let resume = release.clone();
    let task = IoTaskPool::get().spawn(async move {
        while !resume.load(Ordering::Acquire) {
            future::yield_now().await;
        }
        RawSnapshot::capture(&first_root).map_err(|error| error.to_string())
    });
    fixture
        .app
        .world_mut()
        .entity_mut(first)
        .insert(KnowledgeSourceTask(task));
    let second = fixture.queue(&second_root, "b.md", "renamed-b.md", 2);
    fixture.finish(second);
    assert!(
        fixture
            .app
            .world()
            .get::<KnowledgeSourceTask>(first)
            .is_some()
    );
    release.store(true, Ordering::Release);
    fixture.finish(first);
}

#[test]
fn native_move_paths_reconcile_even_when_link_rewriting_reports_failure() {
    let mut fixture = QueuedRenames::new();
    let root = fixture.vault("vault");
    let view = fixture
        .app
        .world_mut()
        .spawn((
            FileView {
                path: PathBuf::new(),
            },
            ExplorerState::default(),
        ))
        .id();
    let tree = fixture
        .app
        .world_mut()
        .spawn(ExplorerTree::new(root.clone()))
        .id();
    let old = root.join("a.md");
    let new = root.join("renamed-a.md");
    fixture
        .app
        .world_mut()
        .entity_mut(view)
        .insert(UsesExplorerTree(tree));
    fixture
        .app
        .world_mut()
        .get_mut::<ExplorerState>(view)
        .unwrap()
        .open_editors
        .push(old.clone());
    let operation = fixture
        .app
        .world_mut()
        .spawn((
            OperationBundle::try_new("file.rename").unwrap().running(),
            OperationTarget::new(view),
            OperationRetained,
        ))
        .id();
    fixture.app.world_mut().trigger(RenameFinished {
        entity: operation,
        moved: Some(ExplorerRenameOutcome {
            old_path: old,
            new_path: new.clone(),
            parent: root,
            was_dir: false,
        }),
        result: Err("Source changed".to_string()),
    });
    fixture.app.world_mut().flush();
    assert_eq!(
        fixture
            .app
            .world()
            .get::<ExplorerState>(view)
            .unwrap()
            .open_editors,
        [new]
    );
    assert_eq!(
        fixture.app.world().get::<OperationState>(operation),
        Some(&OperationState::Failed)
    );
    assert!(fixture.app.world().get::<ExplorerTreeDirty>(view).is_some());
}

#[test]
fn entry_transient_markers_use_sparse_set_storage() {
    let mut world = World::new();
    for id in [
        world.register_component::<PromptDirty>(),
        world.register_component::<VaultRenameActive>(),
        world.register_component::<CapturePending>(),
    ] {
        assert_eq!(
            world.components().get_info(id).unwrap().storage_type(),
            bevy_ecs::component::StorageType::SparseSet
        );
    }
}
