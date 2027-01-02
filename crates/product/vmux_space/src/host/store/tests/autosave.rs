use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

use bevy_time::TimeUpdateStrategy;
use vmux_contract::ArchivedPage;
use vmux_contract::Visit;
use vmux_contract::layout::tab::{Tab, TabWorkspace, TabWorktree};
use vmux_contract::store::WorkspaceStoredPlugin;
use vmux_ecs::time::ClockAdvanced;
use vmux_ecs::{CreatedAt, Cwd, Operation, Order, PrimitivesPlugin};
use vmux_path::AtomicPublication;
use vmux_store::State;

use super::super::hydration::StoreFiles;
use super::super::schema::STORE_SCHEMA_VERSION;
use super::super::*;
use super::{
    BlockingValue, HomeEnvGuard, SaveCount, SerializationGate, WorkspaceSaveFixture, test_settings,
};

#[test]
fn explicit_workspace_saves_wait_for_runtime_restore_commit() {
    if HomeEnvGuard::isolated() {
        return;
    }
    let mut fixture = WorkspaceSaveFixture::new("explicit-waits-for-restore");
    fixture
        .app
        .world_mut()
        .get_mut::<State>(fixture.store)
        .unwrap()
        .phase = vmux_store::Phase::Resolve;
    fixture.app.world_mut().write_message(WorkspaceSaveRequest {
        path: fixture.path.clone(),
    });
    fixture.app.update();
    assert!(!fixture.path.exists());
    assert!(
        fixture
            .app
            .world()
            .get::<PendingWrite>(fixture.store)
            .is_none()
    );
    fixture
        .app
        .world_mut()
        .get_mut::<State>(fixture.store)
        .unwrap()
        .phase = vmux_store::Phase::Ready;
    fixture.app.world_mut().write_message(WorkspaceSaveRequest {
        path: fixture.path.clone(),
    });
    fixture.app.update();
    assert!(fixture.path.is_file());
}

#[test]
fn exit_flushes_pending_workspace_changes_before_debounce() {
    if HomeEnvGuard::isolated() {
        return;
    }
    let mut fixture = WorkspaceSaveFixture::new("exit-flushes-pending-layout");
    fixture
        .app
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
    fixture.app.world_mut().trigger(StoreDirty);
    fixture.app.world_mut().write_message(AppExit::Success);
    fixture.app.update();
    assert!(fixture.path.exists());
    assert_eq!(fixture.app.world().resource::<SaveCount>().0, 1);
    assert!(
        fs::read_to_string(&fixture.path)
            .unwrap()
            .contains("Workspace")
    );
}

#[test]
fn workspace_claims_stack_pages_without_claiming_another_roots_shared_data() {
    if HomeEnvGuard::isolated() {
        return;
    }
    let mut fixture = WorkspaceSaveFixture::new("scoped-workspace-pages");
    let stack = fixture.app.world_mut().spawn(Stack::default()).id();
    let page = fixture
        .app
        .world_mut()
        .spawn((
            PageMetadata {
                url: "file:///workspace".into(),
                ..Default::default()
            },
            Cwd("/workspace".into()),
            ChildOf(stack),
        ))
        .id();
    let restored_page = fixture
        .app
        .world_mut()
        .spawn((
            Save,
            PageMetadata {
                url: "file:///restored".into(),
                ..Default::default()
            },
            ChildOf(stack),
        ))
        .id();
    let other_root = fixture
        .app
        .world_mut()
        .spawn(Name::new("Project store"))
        .id();
    let project = fixture
        .app
        .world_mut()
        .spawn((
            Name::new("Independent project"),
            Cwd("/project".into()),
            CreatedAt(1),
            Order(0),
            ChildOf(other_root),
        ))
        .id();
    assert!(fixture.app.world().get::<Save>(page).is_none());
    assert!(fixture.app.world().get::<Save>(project).is_none());
    fixture.app.update();
    assert!(fixture.app.world().get::<Save>(page).is_some());
    assert!(fixture.app.world().get::<Save>(project).is_none());
    fixture.finish_write();
    fixture
        .app
        .world_mut()
        .entity_mut(page)
        .insert(ChildOf(other_root));
    fixture
        .app
        .world_mut()
        .entity_mut(restored_page)
        .insert(ChildOf(other_root));
    fixture.app.update();
    assert!(fixture.app.world().get::<Save>(page).is_none());
    assert!(fixture.app.world().get::<Save>(restored_page).is_none());
    fixture.finish_write();
}

#[test]
fn exit_waits_for_pending_write_and_saves_the_latest_workspace() {
    if HomeEnvGuard::isolated() {
        return;
    }
    let mut fixture = WorkspaceSaveFixture::new("exit-drains-pending-layout");
    let (sender, result) = mpsc::channel();
    let pending = fixture.path.clone();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.store)
        .insert(PendingWrite {
            capture: Uuid(uuid::Uuid::new_v4().to_string()),
            revision: 1,
            path: pending.clone(),
            result: Some(Mutex::new(result)),
        });
    let writer = thread::spawn(move || {
        thread::sleep(Duration::from_millis(20));
        fs::write(pending, b"older snapshot").unwrap();
        sender.send(Ok(())).unwrap();
    });
    fixture
        .app
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
    fixture.app.world_mut().write_message(AppExit::Success);
    fixture.app.update();
    writer.join().unwrap();
    assert!(
        fs::read_to_string(&fixture.path)
            .unwrap()
            .contains("Workspace")
    );
    assert!(
        fixture
            .app
            .world()
            .get::<PendingWrite>(fixture.store)
            .is_none()
    );
}

#[test]
fn an_explicit_save_drains_detached_io_and_retires_the_operation() {
    if HomeEnvGuard::isolated() {
        return;
    }
    let mut fixture = WorkspaceSaveFixture::new("explicit-drains-detached-write");
    let revision = {
        let mut state = fixture
            .app
            .world_mut()
            .get_mut::<State>(fixture.store)
            .unwrap();
        let revision = state
            .loaded
            .unwrap_or_default()
            .max(state.dirty.unwrap_or_default())
            .max(state.saving.unwrap_or_default());
        state.dirty = Some(revision.saturating_add(1));
        if state.phase == vmux_store::Phase::Ready && state.saving.is_none() {
            let revision = state.dirty.take();
            state.saving = revision;
            revision
        } else {
            None
        }
        .unwrap()
    };
    let (sender, result) = mpsc::channel();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.store)
        .insert(PendingWrite {
            capture: Uuid(uuid::Uuid::new_v4().to_string()),
            revision,
            path: fixture.path.clone(),
            result: Some(Mutex::new(result)),
        });
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.store)
        .remove::<PendingWrite>();
    fixture.app.world_mut().flush();
    assert!(sender.send(Ok(())).is_ok());
    fixture.app.world_mut().write_message(WorkspaceSaveRequest {
        path: fixture.path.clone(),
    });
    fixture.app.update();
    assert!(
        fs::read_to_string(&fixture.path)
            .unwrap()
            .contains("Workspace")
    );
    assert!(
        fixture
            .app
            .world_mut()
            .query_filtered::<Entity, With<Operation>>()
            .iter(fixture.app.world())
            .next()
            .is_none()
    );
    assert!(
        fixture
            .app
            .world()
            .get::<State>(fixture.store)
            .unwrap()
            .saving
            .is_none()
    );
}

#[test]
fn exit_drains_an_attached_writer_after_the_last_space_is_removed() {
    if HomeEnvGuard::isolated() {
        return;
    }
    let mut fixture = WorkspaceSaveFixture::new("exit-without-space");
    let (sender, result) = mpsc::channel();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.store)
        .insert(PendingWrite {
            capture: Uuid(uuid::Uuid::new_v4().to_string()),
            revision: 1,
            path: fixture.path.clone(),
            result: Some(Mutex::new(result)),
        });
    let spaces: Vec<_> = fixture
        .app
        .world_mut()
        .query_filtered::<Entity, With<Space>>()
        .iter(fixture.app.world())
        .collect();
    for entity in spaces {
        fixture.app.world_mut().despawn(entity);
    }
    let path = fixture.path.clone();
    let writer = thread::spawn(move || {
        thread::sleep(Duration::from_millis(20));
        fs::write(path, "accepted snapshot").unwrap();
        sender.send(Ok(())).unwrap();
    });
    fixture.app.world_mut().write_message(AppExit::Success);
    fixture.app.update();
    assert_eq!(
        fs::read_to_string(&fixture.path).unwrap(),
        "accepted snapshot"
    );
    writer.join().unwrap();
}

#[test]
fn clean_workspaces_do_not_write_periodic_snapshots() {
    if HomeEnvGuard::isolated() {
        return;
    }
    let mut fixture = WorkspaceSaveFixture::new("clean-periodic-autosave");
    fixture
        .app
        .world_mut()
        .get_mut::<State>(fixture.store)
        .unwrap()
        .clone_from(&State::default());

    let _ = ClockAdvanced::from((&fixture.clock, Duration::from_secs(61)));
    fixture.app.update();

    assert_eq!(fixture.app.world().resource::<SaveCount>().0, 0);
    assert!(!fixture.path.exists());
}

#[test]
fn retiring_the_store_keeps_inflight_completion_connected_without_publishing_success() {
    if HomeEnvGuard::isolated() {
        return;
    }
    let mut fixture = WorkspaceSaveFixture::new("retired-write-owner");
    let revision = {
        let mut state = fixture
            .app
            .world_mut()
            .get_mut::<State>(fixture.store)
            .unwrap();
        let revision = state
            .loaded
            .unwrap_or_default()
            .max(state.dirty.unwrap_or_default())
            .max(state.saving.unwrap_or_default());
        state.dirty = Some(revision.saturating_add(1));
        if state.phase == vmux_store::Phase::Ready && state.saving.is_none() {
            let revision = state.dirty.take();
            state.saving = revision;
            revision
        } else {
            None
        }
        .unwrap()
    };
    let (sender, result) = mpsc::channel();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.store)
        .insert(PendingWrite {
            capture: Uuid(uuid::Uuid::new_v4().to_string()),
            revision,
            path: fixture.path.clone(),
            result: Some(Mutex::new(result)),
        });
    fixture.app.world_mut().despawn(fixture.store);
    fixture.app.world_mut().flush();
    assert!(sender.send(Ok(())).is_ok());
    fixture.app.update();
    assert_eq!(fixture.app.world().resource::<SaveCount>().0, 0);
}

#[test]
fn failed_restore_without_a_backup_cannot_be_overwritten_by_automatic_or_explicit_saves() {
    if HomeEnvGuard::isolated() {
        return;
    }
    let mut fixture = WorkspaceSaveFixture::new("unprotected-restore");
    AtomicPublication::from((fixture.path.as_ref(), b"original failed restore".as_slice()))
        .result
        .unwrap();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.store)
        .insert(RestoreFailure { backup: None });
    let _ = ClockAdvanced::from((&fixture.clock, Duration::from_secs(61)));
    fixture.app.update();
    assert!(
        fixture
            .app
            .world()
            .get::<PendingWrite>(fixture.store)
            .is_none()
    );
    fixture.app.world_mut().write_message(WorkspaceSaveRequest {
        path: fixture.path.clone(),
    });
    fixture.app.update();
    assert_eq!(
        fs::read_to_string(&fixture.path).unwrap(),
        "original failed restore"
    );
    assert_eq!(fixture.app.world().resource::<SaveCount>().0, 0);
}

#[test]
fn debounce_and_periodic_deadlines_write_one_snapshot() {
    if HomeEnvGuard::isolated() {
        return;
    }
    let mut fixture = WorkspaceSaveFixture::new("coalesced-autosave");

    let _ = ClockAdvanced::from((&fixture.clock, Duration::from_secs(61)));
    fixture.app.update();
    fixture.finish_write();

    assert_eq!(fixture.app.world().resource::<SaveCount>().0, 1);
    assert!(fixture.path.exists());

    let _ = ClockAdvanced::from((&fixture.clock, Duration::from_secs(61)));
    fixture.app.update();

    assert_eq!(fixture.app.world().resource::<SaveCount>().0, 1);
}

#[test]
fn failed_workspace_writes_retry_after_storage_recovers_without_another_edit() {
    if HomeEnvGuard::isolated() {
        return;
    }
    let mut fixture = WorkspaceSaveFixture::new("failed-autosave-retry");
    fs::create_dir_all(&fixture.path).unwrap();
    let _ = ClockAdvanced::from((&fixture.clock, Duration::from_secs(61)));
    fixture.app.update();
    fixture.finish_write();
    assert!(
        fixture
            .app
            .world()
            .get::<State>(fixture.store)
            .unwrap()
            .dirty
            .is_some()
    );
    assert_eq!(fixture.app.world().resource::<SaveCount>().0, 0);
    fs::remove_dir(&fixture.path).unwrap();

    let _ = ClockAdvanced::from((&fixture.clock, Duration::from_secs(61)));
    fixture.app.update();
    fixture.finish_write();

    assert!(fixture.path.is_file());
    assert!(
        fixture
            .app
            .world()
            .get::<State>(fixture.store)
            .unwrap()
            .dirty
            .is_none()
    );
    assert_eq!(fixture.app.world().resource::<SaveCount>().0, 1);
}

#[test]
fn background_serialization_keeps_input_available_and_preserves_edits_made_during_a_write() {
    if HomeEnvGuard::isolated() {
        return;
    }
    let mut fixture = WorkspaceSaveFixture::new("background-save");
    fs::write(&fixture.path, "previous complete snapshot").unwrap();
    let gate = Arc::new(SerializationGate::default());
    fixture
        .app
        .add_plugins(WorkspaceStoredPlugin::<BlockingValue>::default());
    {
        let mut filter = fixture
            .app
            .world_mut()
            .get_mut::<SnapshotFilter>(fixture.store)
            .unwrap();
        filter.components = filter.components.clone().allow::<BlockingValue>();
    }
    fixture.app.world_mut().spawn(BlockingValue(gate.clone()));
    fixture.app.update();
    let _ = ClockAdvanced::from((&fixture.clock, Duration::from_secs(61)));
    fixture.app.update();
    assert!(
        fixture
            .app
            .world()
            .get::<PendingWrite>(fixture.store)
            .is_some()
    );
    gate.wait_started();
    let workspace = fixture
        .app
        .world_mut()
        .query_filtered::<Entity, With<Space>>()
        .single(fixture.app.world())
        .unwrap();
    fixture
        .app
        .world_mut()
        .entity_mut(workspace)
        .insert(Name::new("Changed while saving"));
    fixture.app.update();
    assert!(
        fixture
            .app
            .world()
            .get::<State>(fixture.store)
            .unwrap()
            .dirty
            .is_some()
    );
    assert_eq!(
        fs::read_to_string(&fixture.path).unwrap(),
        "previous complete snapshot"
    );
    gate.release();
    fixture.finish_write();
    assert!(
        fixture
            .app
            .world()
            .get::<State>(fixture.store)
            .unwrap()
            .dirty
            .is_some()
    );
    assert!(
        !fs::read_to_string(&fixture.path)
            .unwrap()
            .contains("Changed while saving")
    );
    let _ = ClockAdvanced::from((&fixture.clock, Duration::from_secs(61)));
    fixture.app.update();
    fixture.finish_write();
    assert!(
        fs::read_to_string(&fixture.path)
            .unwrap()
            .contains("Changed while saving")
    );
    assert!(
        fixture
            .app
            .world()
            .get::<State>(fixture.store)
            .unwrap()
            .dirty
            .is_none()
    );
}

#[test]
fn adding_archived_page_marks_store_dirty() {
    let mut app = App::new();
    app.add_plugins((
        AutoSavePlugin::<WorkspaceStore>::default(),
        WorkspaceStoredPlugin::<ArchivedPage>::default(),
    ));
    let auto_save = app
        .world_mut()
        .spawn(AutoSave::<WorkspaceStore>::default())
        .id();
    app.update();
    app.world_mut()
        .get_mut::<State>(auto_save)
        .unwrap()
        .clone_from(&State::default());
    app.world_mut().spawn((Save, ArchivedPage::default()));
    app.update();
    assert!(app.world().get::<State>(auto_save).unwrap().dirty.is_some());
}

#[test]
fn unchanged_saved_names_do_not_restart_autosave() {
    if HomeEnvGuard::isolated() {
        return;
    }
    let _home = HomeEnvGuard::use_temp_home("saved-name-autosave");
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_plugins((PrimitivesPlugin, WorkspaceStorePlugin));
    app.world_mut().spawn(test_settings());
    let entity = app.world_mut().spawn((Save, Name::new("unchanged"))).id();
    app.update();
    let store = app
        .world_mut()
        .query_filtered::<Entity, With<AutoSave<WorkspaceStore>>>()
        .single(app.world())
        .unwrap();
    app.world_mut()
        .get_mut::<State>(store)
        .unwrap()
        .clone_from(&State::default());
    app.world_mut()
        .entity_mut(entity)
        .insert(Name::new("unchanged"));
    app.update();
    assert!(app.world().get::<State>(store).unwrap().dirty.is_none());
    app.world_mut()
        .entity_mut(entity)
        .insert(Name::new("renamed"));
    app.update();
    assert!(app.world().get::<State>(store).unwrap().dirty.is_some());
}

#[test]
fn adding_visit_marks_store_dirty() {
    let mut app = App::new();
    app.add_plugins((
        AutoSavePlugin::<WorkspaceStore>::default(),
        WorkspaceStoredPlugin::<Visit>::default(),
    ));
    let auto_save = app
        .world_mut()
        .spawn(AutoSave::<WorkspaceStore>::default())
        .id();
    app.update();
    app.world_mut()
        .get_mut::<State>(auto_save)
        .unwrap()
        .clone_from(&State::default());
    app.world_mut().spawn((Save, Visit));
    app.update();
    assert!(app.world().get::<State>(auto_save).unwrap().dirty.is_some());
}

#[test]
fn changing_tab_startup_dir_marks_store_dirty() {
    let mut app = App::new();
    app.add_plugins((
        AutoSavePlugin::<WorkspaceStore>::default(),
        WorkspaceStoredPlugin::<Tab>::default(),
    ));
    let auto_save = app
        .world_mut()
        .spawn(AutoSave::<WorkspaceStore>::default())
        .id();
    let tab = app.world_mut().spawn((Save, Tab::default())).id();
    app.update();
    app.world_mut()
        .get_mut::<State>(auto_save)
        .unwrap()
        .clone_from(&State::default());
    app.world_mut()
        .entity_mut(tab)
        .get_mut::<Tab>()
        .unwrap()
        .startup_dir = Some("/tmp/rebound".into());

    app.update();

    assert!(app.world().get::<State>(auto_save).unwrap().dirty.is_some());
}

#[test]
fn adding_tab_workspace_marks_store_dirty() {
    let mut app = App::new();
    app.add_plugins((
        AutoSavePlugin::<WorkspaceStore>::default(),
        WorkspaceStoredPlugin::<TabWorkspace>::default(),
    ));
    let auto_save = app
        .world_mut()
        .spawn(AutoSave::<WorkspaceStore>::default())
        .id();
    let tab = app.world_mut().spawn((Save, Tab::default())).id();
    app.update();
    app.world_mut()
        .get_mut::<State>(auto_save)
        .unwrap()
        .clone_from(&State::default());
    app.world_mut().entity_mut(tab).insert(TabWorkspace {
        project_dir: "/tmp/project".into(),
    });

    app.update();

    assert!(app.world().get::<State>(auto_save).unwrap().dirty.is_some());
}

#[test]
fn removing_tab_worktree_marks_store_dirty() {
    let mut app = App::new();
    app.add_plugins((
        AutoSavePlugin::<WorkspaceStore>::default(),
        WorkspaceStoredPlugin::<Tab>::default(),
        WorkspaceStoredPlugin::<TabWorktree>::default(),
    ));
    let auto_save = app
        .world_mut()
        .spawn(AutoSave::<WorkspaceStore>::default())
        .id();
    let tab = app
        .world_mut()
        .spawn((
            Save,
            Tab::default(),
            TabWorktree {
                repo_root: "/tmp/repo".into(),
                checkout_dir: "/tmp/worktree".into(),
                branch: "vmux/test".into(),
                base_ref: "main".into(),
            },
        ))
        .id();
    app.update();
    app.world_mut()
        .get_mut::<State>(auto_save)
        .unwrap()
        .clone_from(&State::default());
    app.world_mut().entity_mut(tab).remove::<TabWorktree>();

    app.update();

    assert!(app.world().get::<State>(auto_save).unwrap().dirty.is_some());
}

#[test]
fn failed_schema_writes_retry_instead_of_reporting_a_saved_workspace() {
    if HomeEnvGuard::isolated() {
        return;
    }
    let mut fixture = WorkspaceSaveFixture::new("failed-workspace-schema-write");
    let version = PathBuf::from(StoreFiles(&fixture.path));
    fs::create_dir(&version).unwrap();
    let _ = ClockAdvanced::from((&fixture.clock, Duration::from_secs(61)));
    fixture.app.update();
    fixture.finish_write();
    assert!(
        fixture
            .app
            .world()
            .get::<State>(fixture.store)
            .unwrap()
            .dirty
            .is_some()
    );
    assert_eq!(fixture.app.world().resource::<SaveCount>().0, 0);
    fs::remove_dir(version).unwrap();
    let _ = ClockAdvanced::from((&fixture.clock, Duration::from_secs(61)));
    fixture.app.update();
    fixture.finish_write();
    assert!(
        fixture
            .app
            .world()
            .get::<State>(fixture.store)
            .unwrap()
            .dirty
            .is_none()
    );
    assert_eq!(fixture.app.world().resource::<SaveCount>().0, 1);
    assert_eq!(
        Option::<u32>::from(StoreFiles(&fixture.path)),
        Some(STORE_SCHEMA_VERSION)
    );
}

#[test]
fn auto_save_system_skips_save_without_space() {
    if HomeEnvGuard::isolated() {
        return;
    }
    let mut fixture = WorkspaceSaveFixture::new("auto-save-system-skips-without-space");
    let spaces = fixture
        .app
        .world_mut()
        .query_filtered::<Entity, With<Space>>()
        .iter(fixture.app.world())
        .collect::<Vec<_>>();
    for entity in spaces {
        fixture.app.world_mut().entity_mut(entity).remove::<Space>();
    }
    let _ = ClockAdvanced::from((&fixture.clock, Duration::from_secs(61)));
    fixture.app.update();
    fixture.finish_write();
    assert!(
        !fixture.path.exists(),
        "auto_save must skip when no Space exists"
    );
    assert_eq!(fixture.app.world().resource::<SaveCount>().0, 0);
}
