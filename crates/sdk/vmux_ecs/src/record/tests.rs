use super::*;

#[derive(Component, Reflect, Serialize, Deserialize)]
#[reflect(Component, Serialize, Deserialize, Stored, @Format::from(("preferences", 2)))]
struct Preferences {
    appearance: Appearance,
    #[reflect(ignore)]
    fonts: Vec<Font>,
}

#[derive(Reflect, Serialize, Deserialize)]
enum Appearance {
    Custom {
        foreground: String,
        background: String,
    },
}

#[derive(Serialize, Deserialize)]
struct Font {
    family: String,
    size: u32,
}

#[test]
fn component_codecs_preserve_an_external_nested_schema_and_exclude_runtime_state() {
    let expected = serde_json::json!({
        "appearance": {"Custom": {"foreground": "#eeeeee", "background": "#111111"}},
        "fonts": [{"family": "Mono", "size": 14}, {"family": "Fallback", "size": 16}]
    });
    let scope = Uuid::new_v4();
    let mut record = Record::fixture(scope, Uuid::new_v4(), "", None);
    record.components = vec![StoredComponent {
        key: "preferences".to_string(),
        version: 2,
        value: expected.clone(),
    }];
    let mut app = RecordPlugin::fixture();
    let request = app.world_mut().spawn(RestoreSpec(Graph(vec![record]))).id();
    app.update();
    let Restored(Ok(entities)) = app.world().get::<Restored>(request).unwrap() else {
        panic!("restore independent fixture")
    };
    let entity = entities[0];
    let preferences = app
        .world()
        .get::<Preferences>(entity)
        .expect("materialized typed component");
    assert_eq!(serde_json::to_value(preferences).unwrap(), expected);
    app.world_mut().entity_mut(entity).insert(Dirty::default());
    app.world_mut().entity_mut(request).insert(CaptureSpec {
        scope_id: scope,
        entities: vec![entity],
    });
    app.update();
    let Captured(Ok(records)) = app.world().get::<Captured>(request).unwrap() else {
        panic!("capture generated component metadata")
    };
    assert_eq!(records[0].components.len(), 1);
    assert_eq!(records[0].components[0].key, "preferences");
    assert_eq!(records[0].components[0].version, 2);
    assert_eq!(records[0].components[0].value, expected);
    let records = records.clone();
    let restored = app.world_mut().spawn(RestoreSpec(Graph(records))).id();
    app.update();
    let Restored(Ok(entities)) = app.world().get::<Restored>(restored).unwrap() else {
        panic!("restore captured values")
    };
    let entity = entities[0];
    assert!(app.world().get::<Dirty>(entity).is_none());
    app.world_mut().entity_mut(restored).insert(CaptureSpec {
        scope_id: scope,
        entities: vec![entity],
    });
    app.update();
    let Captured(Ok(records)) = app.world().get::<Captured>(restored).unwrap() else {
        panic!("capture restored values")
    };
    assert_eq!(records[0].components[0].value, expected);
}

impl Record {
    fn fixture(scope: Uuid, id: Uuid, name: &str, parent: Option<Uuid>) -> Self {
        Record {
            scope_id: scope,
            id,
            revision: 7,
            deleted: false,
            components: vec![StoredComponent {
                key: "name".to_string(),
                version: 1,
                value: serde_json::json!(name),
            }],
            relationships: match parent {
                Some(target) => vec![StoredRelationship {
                    key: "parent".to_string(),
                    version: 1,
                    target,
                    position: 0,
                    owned: true,
                }],
                None => Vec::new(),
            },
        }
    }
}

impl RecordPlugin {
    fn fixture() -> App {
        let mut app = App::new();
        app.add_plugins(RecordPlugin);
        let registry = app.world().resource::<AppTypeRegistry>();
        let mut registry = registry.write();
        registry.register::<ChildOf>();
        registry
            .get_mut(TypeId::of::<ChildOf>())
            .unwrap()
            .insert(ReflectRelationship::from((
                PhantomData::<ChildOf>,
                "parent",
                1,
            )));
        drop(registry);
        app
    }
}

#[test]
fn store_systems_restore_child_of_capture_stable_ids_and_keep_newer_edits_dirty() {
    let scope = Uuid::new_v4();
    let root = Uuid::new_v4();
    let child = Uuid::new_v4();
    let mut app = RecordPlugin::fixture();
    let request = app
        .world_mut()
        .spawn(RestoreSpec(Graph(vec![
            Record::fixture(scope, child, "Child", Some(root)),
            Record::fixture(scope, root, "Root", None),
        ])))
        .id();
    app.update();
    let Restored(Ok(entities)) = app.world().get::<Restored>(request).unwrap() else {
        panic!("expected restore")
    };
    let child_entity = entities[0];
    let root_entity = entities[1];
    assert_eq!(
        app.world().get::<ChildOf>(child_entity).unwrap().parent(),
        root_entity
    );
    assert!(app.world().get::<ChildOf>(root_entity).is_none());
    assert!(app.world().get::<Dirty>(child_entity).is_none());
    app.world_mut()
        .entity_mut(child_entity)
        .insert(Name::new("Edited"));
    app.world_mut().get_mut::<Revision>(child_entity).unwrap().0 = 8;
    app.world_mut().entity_mut(request).insert(CaptureSpec {
        scope_id: scope,
        entities: vec![child_entity, root_entity],
    });
    app.update();
    let Captured(Ok(captured)) = app.world().get::<Captured>(request).unwrap() else {
        panic!("expected capture")
    };
    assert_eq!(captured[0].id, child);
    assert_eq!(captured[0].relationships[0].target, root);
    assert_eq!(
        captured[0]
            .components
            .iter()
            .find(|component| component.key == "name")
            .unwrap()
            .value,
        serde_json::json!("Edited")
    );
    assert!(captured[1].relationships.is_empty());
    app.world_mut()
        .entity_mut(child_entity)
        .insert(Name::new("Newer edit"));
    app.world_mut().get_mut::<Revision>(child_entity).unwrap().0 = 9;
    app.world_mut().entity_mut(request).insert(Confirmed(vec![(
        child_entity,
        Receipt {
            operation_id: Uuid::new_v4(),
            entity_id: child,
            revision: 8,
        },
    )]));
    app.update();
    assert!(app.world().get::<Dirty>(child_entity).is_some());
    assert_eq!(app.world().get::<Persisted>(child_entity).unwrap().0, 8);
    for receipt in [
        Receipt {
            operation_id: Uuid::new_v4(),
            entity_id: Uuid::new_v4(),
            revision: 9,
        },
        Receipt {
            operation_id: Uuid::nil(),
            entity_id: child,
            revision: 9,
        },
    ] {
        app.world_mut()
            .entity_mut(request)
            .insert(Confirmed(vec![(child_entity, receipt)]));
        app.update();
        assert!(app.world().get::<Dirty>(child_entity).is_some());
        assert_eq!(app.world().get::<Persisted>(child_entity).unwrap().0, 8);
    }
    app.world_mut().entity_mut(request).insert(Confirmed(vec![(
        child_entity,
        Receipt {
            operation_id: Uuid::new_v4(),
            entity_id: child,
            revision: 9,
        },
    )]));
    app.update();
    assert!(app.world().get::<Dirty>(child_entity).is_none());
    app.world_mut().entity_mut(request).despawn();
    assert!(app.world().get_entity(root_entity).is_err());
    assert!(app.world().get_entity(child_entity).is_err());
}

#[test]
fn graph_restore_rejects_cycles_missing_targets_duplicate_ids_and_mixed_scopes_without_leaks() {
    let scope = Uuid::new_v4();
    let a = Uuid::new_v4();
    let b = Uuid::new_v4();
    let mut unknown = Record::fixture(scope, b, "Unknown", None);
    unknown.components[0].key = "unknown".to_string();
    let mut wrong_version = Record::fixture(scope, b, "Unsupported", None);
    wrong_version.components[0].version = 2;
    let mut invalid_value = Record::fixture(scope, b, "Invalid", None);
    invalid_value.components[0].value = serde_json::json!([]);
    for records in [
        vec![
            Record::fixture(scope, a, "A", Some(b)),
            Record::fixture(scope, b, "B", Some(a)),
        ],
        vec![Record::fixture(scope, a, "A", Some(b))],
        vec![
            Record::fixture(scope, a, "A", None),
            Record::fixture(scope, a, "Duplicate", None),
        ],
        vec![
            Record::fixture(scope, a, "A", None),
            Record::fixture(Uuid::new_v4(), b, "Other scope", None),
        ],
        vec![Record::fixture(scope, a, "A", None), unknown],
        vec![Record::fixture(scope, a, "A", None), wrong_version],
        vec![Record::fixture(scope, a, "A", None), invalid_value],
    ] {
        let mut app = RecordPlugin::fixture();
        let request = app.world_mut().spawn(RestoreSpec(Graph(records))).id();
        app.update();
        assert!(matches!(
            app.world().get::<Restored>(request),
            Some(Restored(Err(_)))
        ));
        let mut identities = app.world_mut().query::<&Id>();
        assert_eq!(identities.iter(app.world()).count(), 0);
    }
}

#[derive(Component, Reflect, Serialize, Deserialize)]
#[reflect(Component, Serialize, Deserialize, Stored, no_auto_register, @Format::from(("name", 1)))]
struct ConflictingName(String);

#[test]
fn ambiguous_storage_keys_refuse_restore_and_capture_without_partial_entities() {
    let scope = Uuid::new_v4();
    let mut app = RecordPlugin::fixture();
    let original = app
        .world_mut()
        .spawn(RestoreSpec(Graph(vec![Record::fixture(
            scope,
            Uuid::new_v4(),
            "Original",
            None,
        )])))
        .id();
    app.update();
    let Restored(Ok(entities)) = app.world().get::<Restored>(original).unwrap() else {
        panic!("restore before conflicting registration")
    };
    let entity = entities[0];
    app.register_type::<ConflictingName>();
    let rejected = app
        .world_mut()
        .spawn(RestoreSpec(Graph(vec![Record::fixture(
            scope,
            Uuid::new_v4(),
            "Rejected",
            None,
        )])))
        .id();
    app.world_mut().entity_mut(original).insert(CaptureSpec {
        scope_id: scope,
        entities: vec![entity],
    });
    app.update();
    assert!(matches!(
        app.world().get::<Restored>(rejected),
        Some(Restored(Err(_)))
    ));
    assert!(matches!(
        app.world().get::<Captured>(original),
        Some(Captured(Err(_)))
    ));
    let mut identities = app.world_mut().query::<&Id>();
    assert_eq!(identities.iter(app.world()).count(), 1);
    assert_eq!(
        app.world().get::<Name>(entity).unwrap().as_str(),
        "Original"
    );
}

#[test]
fn records_and_receipts_preserve_the_existing_json_wire_contract() {
    let value = serde_json::json!({
        "scope_id": "11111111-1111-4111-8111-111111111111",
        "id": "22222222-2222-4222-8222-222222222222",
        "revision": 7,
        "deleted": false,
        "components": [{"key": "preferences", "version": 2, "value": {
            "fonts": [{"family": "Mono", "size": 14}]
        }}],
        "relationships": [{
            "key": "account", "version": 1,
            "target": "33333333-3333-4333-8333-333333333333",
            "position": 0, "owned": true
        }]
    });
    let record: Record = serde_json::from_value(value.clone()).unwrap();
    assert!(bool::from(&record));
    assert_eq!(serde_json::to_value(record).unwrap(), value);
    let value = serde_json::json!({
        "operation_id": "44444444-4444-4444-8444-444444444444",
        "entity_id": "22222222-2222-4222-8222-222222222222",
        "revision": 8
    });
    let receipt: Receipt = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(serde_json::to_value(receipt).unwrap(), value);
}
