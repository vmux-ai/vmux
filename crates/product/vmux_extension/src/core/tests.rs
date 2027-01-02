use std::time::Duration;

use super::*;
use vmux_ecs::OperationState;
use vmux_ecs::time::{self, BackoffPolicy, ClockAdvanced, TimePlugin};

const PACKAGE_ID: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

struct Fixture {
    app: App,
    root: Entity,
    ticket: Ticket,
}

impl Fixture {
    fn new() -> Self {
        let mut app = App::new();
        app.add_plugins((TimePlugin, vmux_ecs::OperationPlugin, CorePlugin));
        let mut index = Index::default();
        let mut entry = ExtEntry {
            id: PACKAGE_ID.into(),
            name: "Example".into(),
            version: "1".into(),
            permissions: vec!["clipboardWrite".into()],
            ..Default::default()
        };
        entry.profile_enabled.insert("personal".into(), false);
        entry.profile_enabled.insert("work".into(), false);
        index.entries.push(entry);
        let root = app
            .world_mut()
            .spawn((Root("/extensions".into()), Seed(Ok(index))))
            .id();
        app.update();
        let ticket = app.world().get::<Scope>(root).unwrap().0.clone();
        Self { app, root, ticket }
    }

    fn submit<B: Bundle>(&mut self, request: B) -> Entity {
        let entity = self.app.world_mut().spawn(request).id();
        self.app.update();
        entity
    }

    fn write(&mut self) -> WriteTaskRequest {
        self.app
            .world_mut()
            .resource_mut::<Messages<WriteTaskRequest>>()
            .drain()
            .next()
            .unwrap()
    }

    fn finish(&mut self, request: &WriteTaskRequest, result: Result<(), String>) {
        self.app.world_mut().write_message(WriteCompleted {
            ticket: request.ticket.clone(),
            operation: request.operation,
            revision: request.revision,
            result,
        });
        self.app.update();
    }

    fn snapshot(&mut self) -> Index {
        self.app
            .world()
            .get::<CatalogSnapshot>(self.root)
            .unwrap()
            .index
            .clone()
            .unwrap()
    }
}

#[test]
fn enabling_requires_approval_and_commits_only_the_selected_profile_after_io() {
    let mut fixture = Fixture::new();
    let refused = fixture.submit(ToggleBundle::from((
        fixture.ticket.clone(),
        "personal".into(),
        ExtToggleRequest {
            id: PACKAGE_ID.into(),
            enabled: true,
            approve_permissions: false,
        },
    )));
    assert_eq!(
        fixture.app.world().get::<OperationState>(refused),
        Some(&OperationState::Failed)
    );
    assert!(
        fixture
            .app
            .world_mut()
            .resource_mut::<Messages<WriteTaskRequest>>()
            .drain()
            .next()
            .is_none()
    );
    let accepted = fixture.submit(ToggleBundle::from((
        fixture.ticket.clone(),
        "personal".into(),
        ExtToggleRequest {
            id: PACKAGE_ID.into(),
            enabled: true,
            approve_permissions: true,
        },
    )));
    let write = fixture.write();
    assert!(
        !fixture.snapshot().entries[0]
            .profile_enabled
            .get("personal")
            .copied()
            .unwrap_or(false)
    );
    fixture.finish(&write, Ok(()));
    let entry = &fixture.snapshot().entries[0];
    assert!(
        entry
            .profile_enabled
            .get("personal")
            .copied()
            .unwrap_or(false)
    );
    assert!(!entry.profile_enabled.get("work").copied().unwrap_or(false));
    assert!(
        crate::snapshot::GrantsCovered::from((
            &entry
                .approved_grants
                .get("personal")
                .cloned()
                .unwrap_or_default(),
            &["clipboardWrite".into()][..],
            &[][..],
        ))
        .0
    );
    assert!(
        entry
            .approved_grants
            .get("work")
            .cloned()
            .unwrap_or_default()
            .permissions
            .is_empty()
    );
    assert_eq!(
        fixture.app.world().get::<OperationState>(accepted),
        Some(&OperationState::Succeeded)
    );
}

#[test]
fn failed_atomic_write_preserves_committed_state_and_a_new_request_can_retry() {
    let mut fixture = Fixture::new();
    let operation = fixture.submit(PinBundle::from((
        fixture.ticket.clone(),
        "personal".into(),
        ExtPinRequest {
            id: PACKAGE_ID.into(),
            pinned: true,
        },
    )));
    let write = fixture.write();
    fixture.finish(&write, Err("disk full".into()));
    assert!(
        !fixture.snapshot().entries[0]
            .profile_pinned
            .get("personal")
            .copied()
            .unwrap_or(false)
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<WriteError>(fixture.root)
            .unwrap()
            .0,
        "disk full"
    );
    assert_eq!(
        fixture.app.world().get::<OperationState>(operation),
        Some(&OperationState::Failed)
    );
    fixture.submit(PinBundle::from((
        fixture.ticket.clone(),
        "personal".into(),
        ExtPinRequest {
            id: PACKAGE_ID.into(),
            pinned: true,
        },
    )));
    let retry = fixture.write();
    fixture.finish(&write, Ok(()));
    assert!(
        !fixture.snapshot().entries[0]
            .profile_pinned
            .get("personal")
            .copied()
            .unwrap_or(false)
    );
    fixture.finish(&retry, Ok(()));
    assert!(
        fixture.snapshot().entries[0]
            .profile_pinned
            .get("personal")
            .copied()
            .unwrap_or(false)
    );
    assert!(
        fixture
            .app
            .world()
            .get::<WriteError>(fixture.root)
            .is_none()
    );
}

#[test]
fn removing_one_profile_retains_the_shared_package_and_other_associations() {
    let mut fixture = Fixture::new();
    fixture.submit(UninstallBundle::from((
        fixture.ticket.clone(),
        "personal".into(),
        ExtUninstallRequest {
            id: PACKAGE_ID.into(),
        },
    )));
    let write = fixture.write();
    fixture.finish(&write, Ok(()));
    let snapshot = fixture.snapshot();
    assert_eq!(snapshot.entries.len(), 1);
    assert!(!snapshot.entries[0].profile_enabled.contains_key("personal"));
    assert!(snapshot.entries[0].profile_enabled.contains_key("work"));
    let cleanup = fixture
        .app
        .world_mut()
        .resource_mut::<Messages<CleanupRequest>>()
        .drain()
        .next()
        .unwrap();
    assert!(!cleanup.package);
    fixture.submit(UninstallBundle::from((
        fixture.ticket.clone(),
        "work".into(),
        ExtUninstallRequest {
            id: PACKAGE_ID.into(),
        },
    )));
    let write = fixture.write();
    fixture.finish(&write, Ok(()));
    assert!(fixture.snapshot().entries.is_empty());
    assert!(
        fixture
            .app
            .world_mut()
            .resource_mut::<Messages<CleanupRequest>>()
            .drain()
            .next()
            .unwrap()
            .package
    );
}

#[test]
fn package_update_narrows_grants_and_disables_a_profile_missing_new_permissions() {
    let mut fixture = Fixture::new();
    fixture.submit(ToggleBundle::from((
        fixture.ticket.clone(),
        "personal".into(),
        ExtToggleRequest {
            id: PACKAGE_ID.into(),
            enabled: true,
            approve_permissions: true,
        },
    )));
    let write = fixture.write();
    fixture.finish(&write, Ok(()));
    let mut update = fixture.snapshot().entries.remove(0);
    update.version = "2".into();
    update.permissions = vec!["tabs".into()];
    fixture.submit(InstallBundle::from((
        fixture.ticket.clone(),
        "personal".into(),
        update,
    )));
    let write = fixture.write();
    fixture.finish(&write, Ok(()));
    let entry = &fixture.snapshot().entries[0];
    assert_eq!(entry.version, "2");
    assert!(
        !entry
            .profile_enabled
            .get("personal")
            .copied()
            .unwrap_or(false)
    );
    assert!(
        entry
            .approved_grants
            .get("personal")
            .cloned()
            .unwrap_or_default()
            .permissions
            .is_empty()
    );
    assert!(entry.profile_enabled.contains_key("work"));
}

#[test]
fn replacing_a_root_cancels_pending_work_and_refuses_late_completion() {
    let mut fixture = Fixture::new();
    let operation = fixture.submit(PinBundle::from((
        fixture.ticket.clone(),
        "personal".into(),
        ExtPinRequest {
            id: PACKAGE_ID.into(),
            pinned: true,
        },
    )));
    let write = fixture.write();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.root)
        .insert(Root("/replacement".into()));
    fixture.app.update();
    fixture.finish(&write, Ok(()));
    assert!(fixture.app.world().get::<Loaded>(fixture.root).is_none());
    assert_eq!(
        fixture.app.world().get::<OperationState>(operation),
        Some(&OperationState::Canceled)
    );
    assert_eq!(
        fixture
            .app
            .world_mut()
            .query_filtered::<Entity, With<Package>>()
            .iter(fixture.app.world())
            .count(),
        0
    );
}

#[test]
fn bootstrap_schedule_applies_runtime_evidence_without_running_application_startup() {
    let mut fixture = Fixture::new();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.root)
        .insert(PreparedEvidence(vec![Evidence {
            id: PACKAGE_ID.into(),
            profile: "personal".into(),
            source_hash: Some("validated-source".into()),
            ..Default::default()
        }]));
    fixture.app.world_mut().run_schedule(ExtensionSchedule);
    assert_eq!(
        fixture.snapshot().entries[0].source_hash,
        "validated-source"
    );
    assert!(
        fixture
            .app
            .world()
            .get::<State>(fixture.root)
            .unwrap()
            .dirty
            .is_some()
    );
    assert!(
        fixture
            .app
            .world_mut()
            .resource_mut::<Messages<WriteTaskRequest>>()
            .drain()
            .next()
            .is_none()
    );
}

#[test]
fn queued_mutations_wait_for_commit_without_blocking_other_roots() {
    let mut fixture = Fixture::new();
    let index = fixture.snapshot();
    let other = fixture
        .app
        .world_mut()
        .spawn((Root("/other-extensions".into()), Seed(Ok(index))))
        .id();
    fixture.app.update();
    let other_ticket = fixture.app.world().get::<Scope>(other).unwrap().0.clone();
    let first = fixture
        .app
        .world_mut()
        .spawn(PinBundle::from((
            fixture.ticket.clone(),
            "personal".into(),
            ExtPinRequest {
                id: PACKAGE_ID.into(),
                pinned: true,
            },
        )))
        .id();
    let second = fixture
        .app
        .world_mut()
        .spawn(ToggleBundle::from((
            fixture.ticket.clone(),
            "personal".into(),
            ExtToggleRequest {
                id: PACKAGE_ID.into(),
                enabled: true,
                approve_permissions: true,
            },
        )))
        .id();
    let independent = fixture
        .app
        .world_mut()
        .spawn(PinBundle::from((
            other_ticket,
            "personal".into(),
            ExtPinRequest {
                id: PACKAGE_ID.into(),
                pinned: true,
            },
        )))
        .id();
    let operations = [first, second, independent];
    fixture.app.update();
    let writes: Vec<_> = fixture
        .app
        .world_mut()
        .resource_mut::<Messages<WriteTaskRequest>>()
        .drain()
        .collect();
    assert_eq!(writes.len(), 2);
    assert_eq!(writes[0].operation, operations[0]);
    assert_eq!(writes[1].operation, operations[2]);
    assert!(
        !fixture.snapshot().entries[0]
            .profile_pinned
            .get("personal")
            .copied()
            .unwrap_or(false)
    );
    assert!(
        !fixture.snapshot().entries[0]
            .profile_enabled
            .get("personal")
            .copied()
            .unwrap_or(false)
    );
    fixture.finish(&writes[0], Ok(()));
    let next = fixture.write();
    assert_eq!(next.operation, operations[1]);
    assert!(
        fixture.snapshot().entries[0]
            .profile_pinned
            .get("personal")
            .copied()
            .unwrap_or(false)
    );
    assert!(
        !fixture.snapshot().entries[0]
            .profile_enabled
            .get("personal")
            .copied()
            .unwrap_or(false)
    );
    fixture.finish(&next, Ok(()));
    let committed = fixture.snapshot();
    assert!(
        committed.entries[0]
            .profile_pinned
            .get("personal")
            .copied()
            .unwrap_or(false)
    );
    assert!(
        committed.entries[0]
            .profile_enabled
            .get("personal")
            .copied()
            .unwrap_or(false)
    );
}

#[test]
fn simultaneous_provisional_installs_share_one_package_and_release_old_epochs() {
    let mut fixture = Fixture::new();
    let id = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    let mut operations = Vec::new();
    for profile in ["personal", "work"] {
        operations.push(
            fixture
                .app
                .world_mut()
                .spawn((
                    OperationBundle::try_new("extension.install")
                        .unwrap()
                        .running(),
                    PendingInstall {
                        ticket: fixture.ticket.clone(),
                        profile: profile.into(),
                        id: id.into(),
                    },
                ))
                .id(),
        );
    }
    fixture.app.update();
    assert_eq!(
        fixture.app.world().get::<OperationState>(operations[0]),
        Some(&OperationState::Canceled)
    );
    assert_eq!(
        fixture.app.world().get::<OperationState>(operations[1]),
        Some(&OperationState::Running)
    );
    let packages: Vec<_> = fixture
        .app
        .world_mut()
        .query_filtered::<(Entity, &Id), With<Package>>()
        .iter(fixture.app.world())
        .filter_map(|(entity, found)| (found.0 == id).then_some(entity))
        .collect();
    assert_eq!(packages.len(), 1);
    let package = packages[0];
    let profiles: Vec<_> = fixture
        .app
        .world_mut()
        .query_filtered::<(&ProfileId, &ChildOf), With<Association>>()
        .iter(fixture.app.world())
        .filter_map(|(profile, parent)| (parent.parent() == package).then_some(profile.0.clone()))
        .collect();
    assert_eq!(profiles, ["work"]);
    assert!(
        fixture
            .snapshot()
            .entries
            .iter()
            .all(|entry| entry.id != id)
    );
    fixture
        .app
        .world_mut()
        .entity_mut(operations[1])
        .insert(OperationState::Canceled);
    fixture.app.update();
    assert!(fixture.app.world().get_entity(package).is_err());
    assert!(
        fixture
            .snapshot()
            .entries
            .iter()
            .all(|entry| entry.id != id)
    );
}

#[test]
fn a_replacement_install_invalidates_the_older_package_operation() {
    let mut fixture = Fixture::new();
    let older = fixture
        .app
        .world_mut()
        .spawn((
            OperationBundle::try_new("extension.install")
                .unwrap()
                .running(),
            PendingInstall {
                ticket: fixture.ticket.clone(),
                profile: "personal".into(),
                id: PACKAGE_ID.into(),
            },
        ))
        .id();
    fixture.app.update();
    let newer = fixture
        .app
        .world_mut()
        .spawn((
            OperationBundle::try_new("extension.install")
                .unwrap()
                .running(),
            PendingInstall {
                ticket: fixture.ticket.clone(),
                profile: "personal".into(),
                id: PACKAGE_ID.into(),
            },
        ))
        .id();
    fixture.app.update();
    assert_eq!(
        fixture.app.world().get::<OperationState>(older),
        Some(&OperationState::Canceled)
    );
    assert!(fixture.app.world().get::<InstallOwner>(newer).is_some());
    assert_eq!(
        fixture.app.world().get::<OperationState>(newer),
        Some(&OperationState::Running)
    );
}

#[test]
fn removing_a_provisional_association_cancels_install_without_publishing_metadata() {
    let mut fixture = Fixture::new();
    let id = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    let operation = fixture
        .app
        .world_mut()
        .spawn((
            OperationBundle::try_new("extension.install")
                .unwrap()
                .running(),
            PendingInstall {
                ticket: fixture.ticket.clone(),
                profile: "personal".into(),
                id: id.into(),
            },
        ))
        .id();
    fixture.app.update();
    let owner = *fixture.app.world().get::<InstallOwner>(operation).unwrap();
    assert!(
        !fixture
            .snapshot()
            .entries
            .iter()
            .any(|entry| entry.id == id)
    );
    fixture.submit(UninstallBundle::from((
        fixture.ticket.clone(),
        "personal".into(),
        ExtUninstallRequest { id: id.into() },
    )));
    fixture.app.update();
    assert_eq!(
        fixture.app.world().get::<OperationState>(operation),
        Some(&OperationState::Canceled)
    );
    assert!(fixture.app.world().get_entity(owner.association).is_err());
    assert!(fixture.app.world().get_entity(owner.package).is_err());
    assert!(
        !fixture
            .snapshot()
            .entries
            .iter()
            .any(|entry| entry.id == id)
    );
}

#[test]
fn unrelated_metadata_commit_keeps_a_provisional_install_alive() {
    let mut fixture = Fixture::new();
    let operation = fixture
        .app
        .world_mut()
        .spawn((
            OperationBundle::try_new("extension.install")
                .unwrap()
                .running(),
            PendingInstall {
                ticket: fixture.ticket.clone(),
                profile: "new-profile".into(),
                id: PACKAGE_ID.into(),
            },
        ))
        .id();
    fixture.app.update();
    let owner = *fixture.app.world().get::<InstallOwner>(operation).unwrap();
    fixture.submit(PinBundle::from((
        fixture.ticket.clone(),
        "personal".into(),
        ExtPinRequest {
            id: PACKAGE_ID.into(),
            pinned: true,
        },
    )));
    let write = fixture.write();
    fixture.finish(&write, Ok(()));
    assert!(fixture.app.world().get_entity(owner.association).is_ok());
    assert_eq!(
        fixture.app.world().get::<OperationState>(operation),
        Some(&OperationState::Running)
    );
}

#[test]
fn removing_the_last_committed_profile_preserves_another_profiles_pending_install() {
    let mut fixture = Fixture::new();
    fixture.submit(UninstallBundle::from((
        fixture.ticket.clone(),
        "personal".into(),
        ExtUninstallRequest {
            id: PACKAGE_ID.into(),
        },
    )));
    let write = fixture.write();
    fixture.finish(&write, Ok(()));
    let mut replacement = fixture.snapshot().entries.remove(0);
    replacement.version = "2".into();
    let operation = fixture
        .app
        .world_mut()
        .spawn((
            OperationBundle::try_new("extension.install")
                .unwrap()
                .running(),
            PendingInstall {
                ticket: fixture.ticket.clone(),
                profile: "new-profile".into(),
                id: PACKAGE_ID.into(),
            },
        ))
        .id();
    fixture.app.update();
    fixture.submit(UninstallBundle::from((
        fixture.ticket.clone(),
        "work".into(),
        ExtUninstallRequest {
            id: PACKAGE_ID.into(),
        },
    )));
    let write = fixture.write();
    fixture.finish(&write, Ok(()));
    fixture.app.update();
    assert!(fixture.snapshot().entries.is_empty());
    assert_eq!(
        fixture.app.world().get::<OperationState>(operation),
        Some(&OperationState::Running)
    );
    let cleanup = fixture
        .app
        .world_mut()
        .resource_mut::<Messages<CleanupRequest>>()
        .drain()
        .next()
        .unwrap();
    assert!(!cleanup.package);
    fixture
        .app
        .world_mut()
        .entity_mut(operation)
        .insert(PreparedInstallBundle::from((
            fixture.ticket.clone(),
            "new-profile".into(),
            replacement,
        )));
    fixture.app.update();
    let write = fixture.write();
    fixture.finish(&write, Ok(()));
    let snapshot = fixture.snapshot();
    assert_eq!(snapshot.entries[0].version, "2");
    assert!(
        snapshot.entries[0]
            .profile_enabled
            .contains_key("new-profile")
    );
    assert!(!snapshot.entries[0].profile_enabled.contains_key("work"));
    assert!(fixture.app.world().get::<InstallOwner>(operation).is_none());
}

#[test]
fn canceled_successful_io_is_compensated_with_the_canonical_snapshot() {
    let mut fixture = Fixture::new();
    let before = fixture.snapshot();
    let operation = fixture.submit(PinBundle::from((
        fixture.ticket.clone(),
        "personal".into(),
        ExtPinRequest {
            id: PACKAGE_ID.into(),
            pinned: true,
        },
    )));
    let write = fixture.write();
    assert!(
        write.snapshot.entries[0]
            .profile_pinned
            .get("personal")
            .copied()
            .unwrap_or(false)
    );
    fixture
        .app
        .world_mut()
        .entity_mut(operation)
        .insert(OperationState::Canceled);
    fixture.finish(&write, Ok(()));
    assert_eq!(fixture.snapshot(), before);
    let repair = fixture.write();
    assert_ne!(repair.operation, operation);
    assert_eq!(repair.snapshot, before);
    fixture.finish(&repair, Ok(()));
    assert!(
        fixture
            .app
            .world()
            .get::<State>(fixture.root)
            .unwrap()
            .dirty
            .is_none()
    );
    assert!(
        fixture
            .app
            .world()
            .get::<WriteError>(fixture.root)
            .is_none()
    );
    assert_eq!(
        fixture.app.world().get::<OperationState>(operation),
        Some(&OperationState::Canceled)
    );
}

#[test]
fn autosave_retries_with_backoff_and_flushes_on_exit() {
    let clock = time::Clock::from(1_700_000_000_000);
    let mut fixture = Fixture::new();
    fixture.app.insert_resource(clock.clone());
    fixture.app.world_mut().entity_mut(fixture.root).insert((
        vmux_store::AutoSave::<CatalogStore>::default(),
        vmux_store::StorePath::from("/extensions"),
        vmux_store::AutoSavePolicy {
            debounce: Duration::from_millis(100),
            periodic: None,
            retry: BackoffPolicy::from((Duration::from_secs(1), Duration::from_secs(4))),
        },
    ));
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.root)
        .insert(PreparedEvidence(vec![Evidence {
            id: PACKAGE_ID.into(),
            profile: "personal".into(),
            source_hash: Some("auto-hash".into()),
            ..Default::default()
        }]));
    fixture.app.update();
    assert!(
        fixture
            .app
            .world_mut()
            .resource_mut::<Messages<WriteTaskRequest>>()
            .drain()
            .next()
            .is_none()
    );

    let _ = ClockAdvanced::from((&clock, Duration::from_millis(100)));
    fixture.app.update();
    let first = fixture.write();
    fixture.finish(&first, Err("disk full".into()));
    assert!(
        fixture
            .app
            .world()
            .get::<State>(fixture.root)
            .unwrap()
            .dirty
            .is_some()
    );

    let _ = ClockAdvanced::from((&clock, Duration::from_millis(500)));
    fixture.app.update();
    assert!(
        fixture
            .app
            .world_mut()
            .resource_mut::<Messages<WriteTaskRequest>>()
            .drain()
            .next()
            .is_none()
    );

    let _ = ClockAdvanced::from((&clock, Duration::from_millis(500)));
    fixture.app.update();
    let retry = fixture.write();
    fixture.finish(&retry, Ok(()));
    assert!(
        fixture
            .app
            .world()
            .get::<State>(fixture.root)
            .unwrap()
            .dirty
            .is_none()
    );
}
