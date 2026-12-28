use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use vmux_cef::prelude::Browsers;
use vmux_contract::event::{ExplorerDocument, ExplorerFileRenamed};
use vmux_contract::knowledge::{
    ApplyVaultRename, CancelVaultRename, PrepareVaultRename, VaultRenameCompleted,
    VaultRenamePrepared,
};
use vmux_ecs::{Dirty, OperationBundle, OperationRetained, OperationState, OperationTarget, Order};

use super::*;
use crate::host::explorer::{ExplorerTree, UsesExplorerTree};

#[derive(Resource, Default)]
struct MockVaultRenames {
    prepared: Vec<(Entity, PathBuf, PathBuf, PathBuf)>,
    applied: Vec<(Entity, PathBuf, PathBuf)>,
    canceled: Vec<Entity>,
    defer_prepare: bool,
}

fn mock_prepare_vault_rename(
    trigger: On<PrepareVaultRename>,
    mut log: ResMut<MockVaultRenames>,
    mut commands: Commands,
) {
    let event = trigger.event();
    log.prepared.push((
        event.entity,
        event.root.clone(),
        event.old.clone(),
        event.new.clone(),
    ));
    if !log.defer_prepare {
        commands.trigger(VaultRenamePrepared {
            entity: event.entity,
            result: Ok(()),
        });
    }
}

fn mock_apply_vault_rename(
    trigger: On<ApplyVaultRename>,
    mut log: ResMut<MockVaultRenames>,
    mut commands: Commands,
) {
    let event = trigger.event();
    log.applied
        .push((event.entity, event.old.clone(), event.new.clone()));
    commands.trigger(VaultRenameCompleted {
        entity: event.entity,
        result: Ok(()),
    });
}

fn mock_cancel_vault_rename(trigger: On<CancelVaultRename>, mut log: ResMut<MockVaultRenames>) {
    log.canceled.push(trigger.event_target());
}

struct RenameFixture {
    directory: vmux_test::TestTempDir,
    app: App,
    view: Entity,
    operation: Entity,
}

impl RenameFixture {
    fn new(destination_exists: bool, defer_prepare: bool) -> Self {
        let directory = vmux_test::TestTempDir::new("vmux-exp-explorer-entry-tests").unwrap();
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
        .insert_resource(MockVaultRenames {
            defer_prepare,
            ..Default::default()
        })
        .add_plugins(ExplorerEntryPlugin)
        .add_observer(mock_prepare_vault_rename)
        .add_observer(mock_apply_vault_rename)
        .add_observer(mock_cancel_vault_rename);
        let view = app.world_mut().spawn_empty().id();
        let operation = app
            .world_mut()
            .spawn((
                OperationBundle::try_new("file.rename").unwrap().running(),
                OperationTarget::new(view),
                OperationRetained,
                Order(1),
                RenamePending {
                    root: root.clone(),
                    old,
                    parent: root.clone(),
                    name: "renamed.md".to_string(),
                },
                VaultRenameRoot(root),
                CapturePending,
            ))
            .id();
        app.update();
        Self {
            directory,
            app,
            view,
            operation,
        }
    }

    fn finish(&mut self) -> OperationState {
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

#[test]
fn accepted_knowledge_rename_keeps_its_io_after_the_view_is_removed() {
    let mut fixture = RenameFixture::new(false, true);
    fixture.app.world_mut().despawn(fixture.view);
    fixture.app.update();
    assert!(
        fixture
            .app
            .world()
            .get::<VaultRenameActive>(fixture.operation)
            .is_some()
    );
    fixture.app.world_mut().trigger(VaultRenamePrepared {
        entity: fixture.operation,
        result: Ok(()),
    });
    assert_eq!(fixture.finish(), OperationState::Succeeded);
    assert!(!fixture.directory.path().join("alpha.md").exists());
    assert!(fixture.directory.path().join("renamed.md").exists());
    assert_eq!(
        fixture
            .app
            .world()
            .resource::<MockVaultRenames>()
            .applied
            .len(),
        1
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
    let mut fixture = RenameFixture::new(true, false);
    assert_eq!(fixture.finish(), OperationState::Failed);
    assert!(fixture.directory.path().join("alpha.md").exists());
    assert_eq!(
        std::fs::read_to_string(fixture.directory.path().join("renamed.md")).unwrap(),
        "# Existing\n"
    );
    assert!(
        fixture
            .app
            .world()
            .resource::<MockVaultRenames>()
            .applied
            .is_empty()
    );
    assert!(
        fixture
            .app
            .world()
            .resource::<MockVaultRenames>()
            .canceled
            .contains(&fixture.operation)
    );
}

struct QueuedRenames {
    directory: vmux_test::TestTempDir,
    app: App,
}

impl QueuedRenames {
    fn new(defer_prepare: bool) -> Self {
        let directory = vmux_test::TestTempDir::new("vmux-exp-explorer-entry-tests").unwrap();
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            bevy_time::TimePlugin,
            vmux_ecs::OperationPlugin,
        ))
        .insert_non_send(Browsers::default())
        .insert_resource(MockVaultRenames {
            defer_prepare,
            ..Default::default()
        })
        .add_plugins(ExplorerEntryPlugin)
        .add_observer(mock_prepare_vault_rename)
        .add_observer(mock_apply_vault_rename)
        .add_observer(mock_cancel_vault_rename);
        app.world_mut().flush();
        Self { directory, app }
    }

    fn vault(&self, name: &str) -> PathBuf {
        let root = self.directory.path().join(name);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("a.md"), "# A\n").unwrap();
        std::fs::write(root.join("b.md"), "# B\n").unwrap();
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
fn same_vault_renames_serialize_their_prepare_and_apply_order() {
    let mut fixture = QueuedRenames::new(false);
    let root = fixture.vault("vault");
    let first = fixture.queue(&root, "a.md", "renamed-a.md", 1);
    let second = fixture.queue(&root, "b.md", "renamed-b.md", 2);
    fixture.finish(second);
    fixture.finish(first);
    let log = fixture.app.world().resource::<MockVaultRenames>();
    assert_eq!(log.prepared.len(), 2);
    assert_eq!(log.prepared[0].0, first);
    assert_eq!(log.prepared[1].0, second);
    assert_eq!(log.applied.len(), 2);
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
    let mut fixture = QueuedRenames::new(true);
    let first_root = fixture.vault("first");
    let second_root = fixture.vault("second");
    let first = fixture.queue(&first_root, "a.md", "renamed-a.md", 1);
    fixture.app.update();
    assert!(
        fixture
            .app
            .world()
            .get::<VaultRenameActive>(first)
            .is_some()
    );
    let second = fixture.queue(&second_root, "b.md", "renamed-b.md", 2);
    fixture.app.update();
    fixture.app.world_mut().trigger(VaultRenamePrepared {
        entity: second,
        result: Ok(()),
    });
    fixture.finish(second);
    assert!(
        fixture
            .app
            .world()
            .get::<VaultRenameActive>(first)
            .is_some()
    );
    fixture.app.world_mut().trigger(VaultRenamePrepared {
        entity: first,
        result: Ok(()),
    });
    fixture.finish(first);
}

#[test]
fn native_move_paths_reconcile_even_when_link_rewriting_reports_failure() {
    let mut fixture = QueuedRenames::new(false);
    let renamed = Arc::new(Mutex::new(Vec::<(PathBuf, PathBuf)>::new()));
    let capture = renamed.clone();
    fixture
        .app
        .add_observer(move |trigger: On<ExplorerFileRenamed>| {
            capture
                .lock()
                .unwrap()
                .push((trigger.old_path.clone(), trigger.new_path.clone()));
        });
    let root = fixture.vault("vault");
    let view = fixture
        .app
        .world_mut()
        .spawn(ExplorerDocument {
            path: PathBuf::new(),
        })
        .id();
    let tree = fixture
        .app
        .world_mut()
        .spawn(ExplorerTree::from(root.clone()))
        .id();
    let old = root.join("a.md");
    let new = root.join("renamed-a.md");
    fixture
        .app
        .world_mut()
        .entity_mut(view)
        .insert(UsesExplorerTree(tree));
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
            old_path: old.clone(),
            new_path: new.clone(),
            parent: root,
            was_dir: false,
        }),
        result: Err("Source changed".to_string()),
    });
    fixture.app.world_mut().flush();
    assert_eq!(renamed.lock().unwrap().as_slice(), &[(old, new)]);
    assert_eq!(
        fixture.app.world().get::<OperationState>(operation),
        Some(&OperationState::Failed)
    );
    assert!(
        fixture
            .app
            .world()
            .get::<Dirty<ExplorerTree>>(view)
            .is_some()
    );
}

#[test]
fn entry_transient_markers_use_sparse_set_storage() {
    let mut world = World::new();
    for id in [
        world.register_component::<Dirty<PromptTarget>>(),
        world.register_component::<VaultRenameActive>(),
        world.register_component::<VaultRenameReady>(),
        world.register_component::<CapturePending>(),
    ] {
        assert_eq!(
            world.components().get_info(id).unwrap().storage_type(),
            bevy_ecs::component::StorageType::SparseSet
        );
    }
}
