use super::*;

#[cfg(feature = "profile-sync")]
#[test]
#[ignore = "requires an explicitly selected isolated local Account and approval service"]
fn two_native_clients_sync_through_the_local_account_without_application_launch() {
    let first_data = TestTempDir::new("vmux-account-sync").unwrap();
    let second_data = TestTempDir::new("vmux-account-sync").unwrap();
    let mut first = Fixture::at(first_data.path());
    first.transfer();
    first.native();
    let first_account = first.account().1;
    let profile = first.profile("personal").0;
    first
        .rename(Uuid::new_v4(), profile, "Native shared name")
        .result
        .unwrap();
    first.select(profile, true).result.unwrap();
    first.synced(profile, 1);
    let mut second = Fixture::at(second_data.path());
    second.transfer();
    second.native();
    let second_account = second.account().1;
    assert_ne!(first_account, second_account);
    second.remote(profile, 1);
    let second_binding = second.account().2;
    second.app.world_mut().write_message(crate::ImportRequest {
        root: second.root,
        profile_id: profile,
        binding_revision: second_binding,
        remote_revision: 1,
    });
    let (entity, directory) = second.imported(profile, "Native shared name");
    assert_eq!(
        second.app.world().get::<Owner>(entity).unwrap().0,
        second.account().0
    );
    let note = second_data
        .path()
        .join("profiles")
        .join(&directory)
        .join("native-fixture.txt");
    std::fs::write(&note, "local data stays on this device").unwrap();
    second
        .rename(Uuid::new_v4(), profile, "Native second device name")
        .result
        .unwrap();
    second.synced(profile, 2);
    first.imported(profile, "Native second device name");
    assert_eq!(
        std::fs::read_to_string(&note).unwrap(),
        "local data stays on this device"
    );
    drop(second);
    let mut reopened = Fixture::at(second_data.path());
    assert_eq!(reopened.profile(&directory).0, profile);
    assert_eq!(reopened.profile(&directory).1, "Native second device name");
    assert_eq!(reopened.account().1, second_account);
    reopened.transfer();
    reopened
        .rename(Uuid::new_v4(), profile, "Native offline edit")
        .result
        .unwrap();
    assert!(reopened.connection().is_none());
    reopened.native();
    reopened.synced(profile, 3);
    first.imported(profile, "Native offline edit");
    assert_eq!(
        std::fs::read_to_string(&note).unwrap(),
        "local data stays on this device"
    );
}

#[test]
fn synchronized_names_refuse_oversized_utf8_without_losing_offline_edits() {
    let data = TestTempDir::new("vmux-account-sync").unwrap();
    let mut fixture = Fixture::at(data.path());
    fixture.gateway(Uuid::from_u128(99), true);
    fixture.connect();
    fixture.phase(Phase::Connected);
    let profile = fixture.profile("personal").0;
    let long_name = "日".repeat(86);
    fixture
        .rename(Uuid::new_v4(), profile, &long_name)
        .result
        .unwrap();
    assert_eq!(
        fixture.select(profile, true).result.unwrap_err().kind(),
        crate::FailureKind::InvalidName
    );
    let boundary_name = format!("{}a", "日".repeat(85));
    fixture
        .rename(Uuid::new_v4(), profile, &boundary_name)
        .result
        .unwrap();
    fixture.select(profile, true).result.unwrap();
    let committed = fixture.profile("personal");
    assert_eq!(
        fixture
            .rename(Uuid::new_v4(), profile, &long_name)
            .result
            .unwrap_err()
            .kind(),
        crate::FailureKind::InvalidName
    );
    assert_eq!(fixture.profile("personal"), committed);
    fixture.select(profile, false).result.unwrap();
    fixture
        .rename(Uuid::new_v4(), profile, &long_name)
        .result
        .unwrap();
    drop(fixture);
    let mut reopened = Fixture::at(data.path());
    assert_eq!(reopened.profile("personal").1, long_name);
}

#[cfg(feature = "profile-sync")]
#[test]
fn malformed_remote_pages_are_rejected_before_any_profile_or_cursor_is_published() {
    for case in [
        "duplicate",
        "descending",
        "cursor",
        "partial",
        "scope",
        "name",
        "tombstone",
    ] {
        let data = TestTempDir::new("vmux-account-sync").unwrap();
        let mut fixture = Fixture::at(data.path());
        fixture.transfer();
        fixture.gateway(Uuid::from_u128(99), true);
        fixture.connect();
        fixture.phase(Phase::Connected);
        let first = fixture.received(Uuid::from_u128(1), 1, Some("First"));
        let mut second = fixture.received(Uuid::from_u128(2), 1, Some("Second"));
        let mut next = None;
        let records = match case {
            "duplicate" => vec![first.clone(), first],
            "descending" => vec![second, first],
            "cursor" => {
                next = Some(Uuid::from_u128(99));
                (1..=16)
                    .map(|id| fixture.received(Uuid::from_u128(id), 1, Some("Page")))
                    .collect()
            }
            "partial" => {
                next = Some(second.id);
                vec![first, second]
            }
            "scope" => {
                second.scope_id = Uuid::from_u128(100);
                vec![first, second]
            }
            "name" => {
                second.components[1].value = serde_json::Value::String("日".repeat(86));
                vec![first, second]
            }
            "tombstone" => {
                second.deleted = true;
                second.components[1].key = "private_path".into();
                vec![first, second]
            }
            _ => unreachable!(),
        };
        fixture.page(records, next);
        let world = fixture.app.world_mut();
        assert_eq!(
            world
                .query_filtered::<Entity, With<crate::sync_runtime::RemoteProfile>>()
                .iter(world)
                .count(),
            0,
            "{case}"
        );
        assert_eq!(
            world
                .resource_mut::<Messages<crate::sync::ListRequest>>()
                .drain()
                .count(),
            0,
            "{case}"
        );
    }
}

#[cfg(feature = "profile-sync")]
#[test]
fn enabling_transfer_honors_saved_consent_without_uploading_unselected_profiles() {
    let data = TestTempDir::new("vmux-account-sync").unwrap();
    let mut fixture = Fixture::at(data.path());
    fixture.gateway(Uuid::from_u128(99), true);
    fixture.connect();
    fixture.phase(Phase::Connected);
    let selected = fixture.profile("personal").0;
    let unselected = fixture
        .create(Uuid::new_v4(), "Unselected profile")
        .result
        .unwrap()
        .entity_id;
    fixture.select(selected, true).result.unwrap();
    drop(fixture);
    let mut fixture = Fixture::at(data.path());
    fixture.transfer();
    fixture.gateway(Uuid::from_u128(99), true);
    fixture.connect();
    fixture.phase(Phase::Connected);
    let upload = fixture.upload();
    assert_eq!(upload.change.id, selected);
    assert_ne!(upload.change.id, unselected);
    let database = rusqlite::Connection::open(data.path().join("accounts.sqlite")).unwrap();
    let queued: Vec<String> = database
        .prepare("select distinct profile_id from profile_outbox")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(queued, vec![selected.to_string()]);
}

#[cfg(feature = "profile-sync")]
#[test]
fn restart_reaches_a_later_profile_without_reseeding_a_truncated_outbox() {
    let data = TestTempDir::new("vmux-account-sync").unwrap();
    let mut fixture = Fixture::at(data.path());
    fixture.transfer();
    fixture.gateway(Uuid::from_u128(99), true);
    fixture.connect();
    fixture.phase(Phase::Connected);
    fixture.flag(2, false);
    let blocked = fixture.profile("personal").0;
    fixture.select(blocked, true).result.unwrap();
    for index in 0..20 {
        fixture
            .rename(Uuid::new_v4(), blocked, &format!("Offline edit {index}"))
            .result
            .unwrap();
    }
    let later = fixture
        .create(Uuid::new_v4(), "Later profile")
        .result
        .unwrap()
        .entity_id;
    fixture.select(later, true).result.unwrap();
    let database = rusqlite::Connection::open(data.path().join("accounts.sqlite")).unwrap();
    let expected: Vec<String> = database
        .prepare("select id from profile_outbox order by sequence")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert!(expected.len() > 16);
    drop(fixture);
    let mut fixture = Fixture::at(data.path());
    fixture.transfer();
    fixture.gateway(Uuid::from_u128(99), true);
    fixture.connect();
    fixture.phase(Phase::Connected);
    let first = fixture.upload();
    assert_eq!(first.change.id, blocked);
    fixture
        .app
        .world_mut()
        .entity_mut(first.entity)
        .insert(crate::cloud::transport::Reply(Some(Ok(
            crate::wire::Response::Conflict { current: None },
        ))));
    fixture.conflict(blocked);
    let upload = fixture.upload();
    assert_eq!(upload.change.id, later);
    let retained: Vec<String> = database
        .prepare("select id from profile_outbox order by sequence")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(retained, expected);
}

#[cfg(feature = "profile-sync")]
#[test]
fn enabling_admission_again_restarts_remote_listing_on_the_same_connection() {
    let data = TestTempDir::new("vmux-account-sync").unwrap();
    let mut fixture = Fixture::at(data.path());
    fixture.transfer();
    fixture.gateway(Uuid::from_u128(99), true);
    fixture.connect();
    let connection = fixture.phase(Phase::Connected);
    TestDriver(&mut fixture.app)
        .drive_until(Duration::from_secs(5), |world| {
            !world
                .resource::<Messages<crate::sync::ListRequest>>()
                .is_empty()
        })
        .unwrap();
    let request = TestDriver(&mut fixture.app)
        .drain_messages::<crate::sync::ListRequest>()
        .into_iter()
        .next()
        .unwrap();
    fixture.flag(2, false);
    fixture
        .app
        .world_mut()
        .entity_mut(request.entity)
        .insert(crate::cloud::transport::Reply(Some(Ok(
            crate::wire::Response::Entities {
                entities: Vec::new(),
                next: None,
            },
        ))));
    fixture.app.update();
    fixture.flag(3, true);
    let remote = Uuid::new_v4();
    let record = fixture.received(remote, 1, Some("Remote after resume"));
    fixture.page(vec![record], None);
    fixture.remote(remote, 1);
    assert_eq!(fixture.connection(), Some(connection));
}

#[test]
fn development_approval_accepts_ipv6_loopback_and_refuses_remote_plaintext() {
    for (host, uri, accepted) in [
        ("::1", "http://[::1]:18791/development/devices", true),
        (
            "localhost",
            "http://127.0.0.1:18791/development/devices",
            true,
        ),
        ("::1", "http://[2001:db8::1]/devices", false),
        ("accounts.example", "http://[::1]:18791/devices", false),
        ("::1", "http://user:secret@[::1]:18791/devices", false),
        ("accounts.example", "https://accounts.example/devices", true),
    ] {
        let data = TestTempDir::new("vmux-account-sync").unwrap();
        let mut fixture = Fixture::at(data.path());
        fixture.gateway(Uuid::from_u128(99), false);
        fixture
            .app
            .world_mut()
            .entity_mut(fixture.root)
            .insert(Server {
                host: host.into(),
                port: 8788,
            });
        fixture.connect();
        let connection = fixture.phase(Phase::Authorizing);
        fixture.app.world_mut().entity_mut(connection).insert((
            Authorized,
            Authorization {
                user_code: "EXPLICIT-APPROVAL".into(),
                verification_uri: uri.into(),
            },
            Grant {
                code: "bounded-development-grant".into(),
                expires: std::time::Instant::now() + std::time::Duration::from_secs(60),
                interval: 1,
            },
        ));
        let root = fixture.root;
        TestDriver(&mut fixture.app)
            .drive_until(Duration::from_secs(5), |world| {
                world.get::<crate::ConnectionError>(root).is_some()
                    || world.get::<Phase>(connection) == Some(&Phase::AwaitingApproval)
            })
            .expect(uri);
        let actual = fixture
            .app
            .world()
            .get::<crate::ConnectionError>(root)
            .is_none();
        let development = matches!(vmux_profile::BUILD_PROFILE, "dev" | "local");
        let expected = accepted && (development || uri.starts_with("https://"));
        assert_eq!(actual, expected, "{host} {uri}");
    }
}

#[cfg(feature = "profile-sync")]
#[test]
fn conflict_resolution_waits_for_failed_conflict_writes_to_recover() {
    let data = TestTempDir::new("vmux-account-sync").unwrap();
    let mut fixture = Fixture::at(data.path());
    fixture.transfer();
    fixture.gateway(Uuid::from_u128(99), true);
    fixture.connect();
    fixture.phase(Phase::Connected);
    let profile = fixture.profile("personal").0;
    fixture.select(profile, true).result.unwrap();
    let upload = fixture.upload();
    let database = rusqlite::Connection::open(data.path().join("accounts.sqlite")).unwrap();
    database
        .execute_batch(
            "create trigger reject_conflict before update of value on profile_outbox
         when json_extract(new.value, '$.conflicted') = 1
         begin select raise(abort, 'injected conflict write failure'); end;",
        )
        .unwrap();
    let record = fixture.received(profile, 5, Some("Committed remote name"));
    fixture
        .app
        .world_mut()
        .entity_mut(upload.entity)
        .insert(crate::cloud::transport::Reply(Some(Ok(
            crate::wire::Response::Conflict {
                current: Some(record),
            },
        ))));
    fixture.app.update();
    fixture
        .create(Uuid::new_v4(), "Independent local save")
        .result
        .unwrap();
    let account = fixture.account().0;
    let target = profile.to_string();
    let activity = fixture
        .app
        .world_mut()
        .query_filtered::<(&Id, &Owner, &ProfileSyncActivity), With<Profile>>()
        .iter(fixture.app.world())
        .find(|(id, owner, _)| owner.0 == account && id.0 == target)
        .map(|(_, _, activity)| activity.clone())
        .unwrap();
    assert!(activity.active && activity.conflict.is_some());
    let persisted: bool = database
        .query_row(
            "select json_extract(value, '$.conflicted') from profile_outbox where id=?1",
            [upload.change.operation_id.to_string()],
            |row| row.get(0),
        )
        .unwrap();
    assert!(!persisted);
    database
        .execute_batch("drop trigger reject_conflict;")
        .unwrap();
    fixture.conflict(profile);
    let persisted: bool = database
        .query_row(
            "select json_extract(value, '$.conflicted') from profile_outbox where id=?1",
            [upload.change.operation_id.to_string()],
            |row| row.get(0),
        )
        .unwrap();
    assert!(persisted);
}

#[cfg(feature = "profile-sync")]
#[test]
fn remote_conflict_resolution_rejects_stale_intent_and_rolls_back_a_failed_checkpoint() {
    let data = TestTempDir::new("vmux-account-sync").unwrap();
    let mut fixture = Fixture::at(data.path());
    fixture.transfer();
    fixture.gateway(Uuid::from_u128(99), true);
    fixture.connect();
    fixture.phase(Phase::Connected);
    let profile = fixture.profile("personal").0;
    fixture.select(profile, true).result.unwrap();
    let upload = fixture.upload();
    let remote = fixture.received(profile, 4, Some("Remote name"));
    fixture
        .app
        .world_mut()
        .entity_mut(upload.entity)
        .insert(crate::cloud::transport::Reply(Some(Ok(
            crate::wire::Response::Conflict {
                current: Some(remote),
            },
        ))));
    let conflict = fixture.conflict(profile);
    let local = fixture.profile("personal");
    let binding_revision = fixture.account().2;
    let mut request = crate::UseRemoteRequest {
        root: fixture.root,
        profile_id: profile,
        binding_revision: binding_revision - 1,
        local_revision: local.3,
        remote_revision: 4,
        conflict_id: conflict,
    };
    fixture.app.world_mut().write_message(request);
    fixture.app.update();
    assert_eq!(fixture.profile("personal"), local);
    assert_eq!(fixture.conflict(profile), conflict);
    fixture
        .rename(Uuid::new_v4(), profile, "New local edit")
        .result
        .unwrap();
    request = crate::UseRemoteRequest {
        root: fixture.root,
        profile_id: profile,
        binding_revision,
        local_revision: local.3,
        remote_revision: 4,
        conflict_id: conflict,
    };
    fixture.app.world_mut().write_message(request);
    fixture.app.update();
    let current = fixture.profile("personal");
    assert_eq!(current.1, "New local edit");
    assert_eq!(fixture.conflict(profile), conflict);
    let database = rusqlite::Connection::open(data.path().join("accounts.sqlite")).unwrap();
    let pending: Vec<String> = database
        .prepare("select value from profile_outbox order by sequence")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    database.execute_batch("create trigger refuse_checkpoint before insert on profile_checkpoint begin select raise(abort, 'checkpoint refused'); end;").unwrap();
    fixture
        .app
        .world_mut()
        .write_message(crate::UseRemoteRequest {
            root: fixture.root,
            profile_id: profile,
            binding_revision,
            local_revision: current.3,
            remote_revision: 4,
            conflict_id: conflict,
        });
    TestDriver(&mut fixture.app)
        .drive_until(Duration::from_secs(8), |world| {
            let messages = world.resource::<Messages<MutationCompleted>>();
            messages
                .get_cursor()
                .read(messages)
                .any(|result| result.result.is_err())
        })
        .expect("failed adoption was not reported");
    let _ = TestDriver(&mut fixture.app).drain_messages::<MutationCompleted>();
    assert_eq!(fixture.profile("personal"), current);
    assert_eq!(fixture.conflict(profile), conflict);
    let retained: Vec<String> = database
        .prepare("select value from profile_outbox order by sequence")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(retained, pending);
    database
        .execute_batch("drop trigger refuse_checkpoint;")
        .unwrap();
    fixture
        .app
        .world_mut()
        .write_message(crate::UseRemoteRequest {
            root: fixture.root,
            profile_id: profile,
            binding_revision,
            local_revision: current.3,
            remote_revision: 4,
            conflict_id: conflict,
        });
    fixture.imported(profile, "Remote name");
    drop(fixture);
    let mut reopened = Fixture::at(data.path());
    assert_eq!(reopened.profile("personal").1, "Remote name");
    let count: u64 = database
        .query_row("select count(*) from profile_outbox", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 0);
}

#[cfg(feature = "profile-sync")]
#[test]
fn edits_during_a_send_use_the_acknowledged_base_and_keep_the_committed_local_name() {
    let data = TestTempDir::new("vmux-account-sync").unwrap();
    let mut fixture = Fixture::at(data.path());
    fixture.transfer();
    fixture.gateway(Uuid::from_u128(99), true);
    fixture.connect();
    fixture.phase(Phase::Connected);
    let profile = fixture.profile("personal").0;
    fixture.select(profile, true).result.unwrap();
    let first = fixture.upload();
    fixture
        .rename(Uuid::new_v4(), profile, "Later committed name")
        .result
        .unwrap();
    fixture
        .app
        .world_mut()
        .entity_mut(first.entity)
        .insert(crate::cloud::transport::Reply(Some(Ok(
            crate::wire::Response::Committed(vmux_ecs::record::Receipt {
                operation_id: first.change.operation_id,
                entity_id: profile,
                revision: 1,
            }),
        ))));
    let later = fixture.upload();
    assert_eq!(later.change.base_revision, 1);
    assert_ne!(later.change.operation_id, first.change.operation_id);
    assert_eq!(fixture.profile("personal").1, "Later committed name");
    assert_eq!(later.change.name.as_deref(), Some("Later committed name"));
}

#[cfg(feature = "profile-sync")]
#[test]
fn revoking_consent_closes_the_dispatch_of_an_already_prepared_frame() {
    let data = TestTempDir::new("vmux-account-sync").unwrap();
    let mut fixture = Fixture::at(data.path());
    fixture.transfer();
    fixture.gateway(Uuid::from_u128(99), true);
    fixture.connect();
    fixture.phase(Phase::Connected);
    let profile = fixture.profile("personal").0;
    fixture.select(profile, true).result.unwrap();
    let request = fixture.upload();
    let entity = request.entity;
    let connection = request.connection;
    let change = request.change.clone();
    let permits =
        |app: &mut App, entity: Entity, connection: Entity, change: crate::wire::ProfileChange| {
            app.world_mut()
                .run_system_once(
                    move |sessions: Query<&crate::sync_runtime::SyncSession, With<crate::Root>>,
                          dispatches: Query<
                        crate::sync_runtime::DispatchContext,
                        With<crate::sync_runtime::Outbound>,
                    >,
                          profiles: Query<
                        crate::sync_runtime::ProfileContext,
                        (With<Profile>, Without<crate::mutations::Proposal>),
                    >,
                          selections: Query<
                        (&ChildOf, &crate::mutations::Target, &SyncEnabled),
                        With<vmux_ecs::Operation>,
                    >| {
                        dispatches.get(entity).is_ok_and(|pending| {
                            let root = pending.parent.parent();
                            let matches = pending.id.0 == change.operation_id.to_string()
                                && pending.target.0 == change.id
                                && pending.base.0 == Some(change.base_revision)
                                && pending.sent.connection == connection
                                && pending.deleted == change.name.is_none()
                                && (pending.deleted
                                    || pending.name.map(|name| name.as_str())
                                        == change.name.as_deref());
                            matches
                                && sessions.get(root).is_ok_and(|session| {
                                    session.connection == Some(connection)
                                        && session.origin == *pending.origin
                                        && session.binding_revision == pending.sent.binding_revision
                                        && !selections.iter().any(|(parent, target, enabled)| {
                                            parent.parent() == root
                                                && target.0 == change.id
                                                && !enabled.0
                                        })
                                        && profiles.iter().any(|profile| {
                                            profile.id.0 == change.id.to_string()
                                                && profile.enabled.is_some_and(|enabled| enabled.0)
                                                && profile.owner.0 == session.account
                                                && (profile.origin != Some(&session.origin)
                                                    || !profile.deleted)
                                        })
                                })
                        })
                    },
                )
                .unwrap()
        };
    assert!(permits(&mut fixture.app, entity, connection, change));
    fixture.select(profile, false).result.unwrap();
    let change = request.change;
    assert!(!permits(&mut fixture.app, entity, connection, change));
    assert!(data.path().join("profiles/personal").exists());
}

#[cfg(feature = "profile-sync")]
#[test]
fn remote_import_updates_and_tombstones_preserve_local_account_identity_and_files() {
    let data = TestTempDir::new("vmux-account-sync").unwrap();
    let mut fixture = Fixture::at(data.path());
    let local_account = fixture.account().1;
    fixture.transfer();
    fixture.gateway(Uuid::from_u128(99), true);
    fixture.connect();
    fixture.phase(Phase::Connected);
    let profile = Uuid::new_v4();
    fixture.listed(vec![fixture.received(profile, 1, Some("Imported name"))]);
    let binding_revision = fixture.account().2;
    fixture.app.world_mut().write_message(crate::ImportRequest {
        root: fixture.root,
        profile_id: profile,
        binding_revision,
        remote_revision: 1,
    });
    let (entity, directory) = fixture.imported(profile, "Imported name");
    let file = data
        .path()
        .join("profiles")
        .join(&directory)
        .join("private-fixture");
    std::fs::write(&file, b"retained local contents").unwrap();
    fixture.listed(vec![fixture.received(profile, 2, Some("Changed remotely"))]);
    assert_eq!(fixture.imported(profile, "Changed remotely").1, directory);
    fixture.listed(vec![fixture.received(profile, 3, None)]);
    TestDriver(&mut fixture.app)
        .drive_until(Duration::from_secs(8), |world| {
            !world
                .get::<SyncEnabled>(entity)
                .is_some_and(|enabled| enabled.0)
        })
        .expect("remote deletion did not close transfer");
    assert_eq!(fixture.account().1, local_account);
    assert_eq!(std::fs::read(file).unwrap(), b"retained local contents");
    drop(fixture);
    let mut restored = Fixture::at(data.path());
    assert_eq!(restored.account().1, local_account);
    assert_eq!(restored.profile(&directory).0, profile);
    assert_eq!(restored.profile(&directory).1, "Changed remotely");
}
