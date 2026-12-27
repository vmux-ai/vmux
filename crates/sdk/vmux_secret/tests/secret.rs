use bevy_app::App;
use bevy_ecs::component::StorageType;
use bevy_ecs::message::Messages;
use bevy_ecs::prelude::*;
use vmux_secret::{
    Backend, BackendKind, DefaultStore, DeleteRequest, Deleted, Failed, GetRequest, Key, Loaded,
    Operation, OperationKind, Outcome, OutcomeKind, SecretError, SecretPlugin, SetRequest, Stored,
    Value,
};

fn memory_app() -> (App, Entity) {
    let mut app = App::new();
    app.add_plugins(SecretPlugin::memory());
    let store = app
        .world_mut()
        .query_filtered::<Entity, With<DefaultStore>>()
        .single(app.world())
        .expect("default secret store entity");
    (app, store)
}

fn drain_messages<M: Message>(app: &mut App) -> Vec<M> {
    app.world_mut()
        .resource_mut::<Messages<M>>()
        .drain()
        .collect()
}

#[test]
fn memory_secret_crud_lifecycle_and_overwrite() {
    let (mut app, store) = memory_app();
    let key = Key::try_from(("vmux.openai", "default")).expect("valid secret key");

    app.world_mut().write_message(GetRequest {
        store,
        key: key.clone(),
    });
    app.update();
    let loaded = drain_messages::<Loaded>(&mut app);
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].store, store);
    assert_eq!(loaded[0].key, key);
    assert!(loaded[0].value.is_none());

    app.world_mut().write_message(SetRequest {
        store,
        key: key.clone(),
        value: Value::from("sk-initial-token"),
    });
    app.update();
    let stored = drain_messages::<Stored>(&mut app);
    assert_eq!(
        stored,
        vec![Stored {
            store,
            key: key.clone(),
        }]
    );

    app.world_mut().write_message(GetRequest {
        store,
        key: key.clone(),
    });
    app.update();
    let loaded = drain_messages::<Loaded>(&mut app);
    assert_eq!(loaded.len(), 1);
    assert_eq!(
        loaded[0].value.as_ref().map(AsRef::<str>::as_ref),
        Some("sk-initial-token")
    );

    app.world_mut().write_message(SetRequest {
        store,
        key: key.clone(),
        value: Value::from("sk-rotated-token"),
    });
    app.update();
    let _ = drain_messages::<Stored>(&mut app);

    app.world_mut().write_message(GetRequest {
        store,
        key: key.clone(),
    });
    app.update();
    let loaded = drain_messages::<Loaded>(&mut app);
    assert_eq!(loaded.len(), 1);
    assert_eq!(
        loaded[0].value.as_ref().map(AsRef::<str>::as_ref),
        Some("sk-rotated-token")
    );

    app.world_mut().write_message(DeleteRequest {
        store,
        key: key.clone(),
    });
    app.update();
    let deleted = drain_messages::<Deleted>(&mut app);
    assert_eq!(
        deleted,
        vec![Deleted {
            store,
            key: key.clone(),
        }]
    );

    app.world_mut().write_message(GetRequest {
        store,
        key: key.clone(),
    });
    app.update();
    let loaded = drain_messages::<Loaded>(&mut app);
    assert_eq!(loaded.len(), 1);
    assert!(loaded[0].value.is_none());
    assert!(drain_messages::<Failed>(&mut app).is_empty());
}

#[test]
fn invalid_keys_are_rejected_at_try_from_and_message_boundaries() {
    for (service, account) in [
        ("", "account"),
        ("   ", "account"),
        ("service", ""),
        ("service", "   "),
        ("bad\0service", "account"),
        ("service", "bad\naccount"),
        ("service", "bad\raccount"),
    ] {
        assert_eq!(
            Key::try_from((service, account)),
            Err(SecretError::InvalidKey)
        );
    }

    let (mut app, store) = memory_app();
    let raw_invalid = Key {
        service: "   ".to_string(),
        account: "acct".to_string(),
    };
    app.world_mut().write_message(SetRequest {
        store,
        key: raw_invalid.clone(),
        value: Value::from("never-stored"),
    });
    app.world_mut().write_message(GetRequest {
        store,
        key: raw_invalid.clone(),
    });
    app.world_mut().write_message(DeleteRequest {
        store,
        key: raw_invalid.clone(),
    });
    app.update();

    let failures = drain_messages::<Failed>(&mut app);
    assert_eq!(failures.len(), 3);
    assert!(failures.iter().all(|event| event.store == store));
    assert!(
        failures
            .iter()
            .all(|event| event.error == SecretError::InvalidKey)
    );
    assert!(drain_messages::<Stored>(&mut app).is_empty());
    assert!(drain_messages::<Loaded>(&mut app).is_empty());
    assert!(drain_messages::<Deleted>(&mut app).is_empty());
}

#[test]
fn multiple_isolated_store_entities_coexist() {
    let (mut app, store_a) = memory_app();
    let store_b = app
        .world_mut()
        .spawn((
            Name::new("Secondary memory store"),
            Backend::from(BackendKind::Memory),
        ))
        .id();
    let key = Key::try_from(("shared.service", "api-key")).expect("valid key");

    app.world_mut().write_message(SetRequest {
        store: store_a,
        key: key.clone(),
        value: Value::from("secret-alpha"),
    });
    app.world_mut().write_message(SetRequest {
        store: store_b,
        key: key.clone(),
        value: Value::from("secret-beta"),
    });
    app.update();
    let _ = drain_messages::<Stored>(&mut app);

    app.world_mut().write_message(DeleteRequest {
        store: store_a,
        key: key.clone(),
    });
    app.update();
    let _ = drain_messages::<Deleted>(&mut app);

    app.world_mut().write_message(GetRequest {
        store: store_a,
        key: key.clone(),
    });
    app.world_mut().write_message(GetRequest {
        store: store_b,
        key: key.clone(),
    });
    app.update();

    let loaded = drain_messages::<Loaded>(&mut app);
    assert_eq!(loaded.len(), 2);
    let from_a = loaded.iter().find(|event| event.store == store_a);
    let from_b = loaded.iter().find(|event| event.store == store_b);
    assert_eq!(from_a.and_then(|event| event.value.as_ref()), None);
    assert_eq!(
        from_b
            .and_then(|event| event.value.as_ref())
            .map(AsRef::<str>::as_ref),
        Some("secret-beta")
    );
}

#[test]
fn missing_store_entity_emits_backend_unavailable() {
    let (mut app, _) = memory_app();
    let ghost = app.world_mut().spawn_empty().id();
    let key = Key::try_from(("svc", "acct")).expect("valid key");

    app.world_mut().write_message(GetRequest {
        store: ghost,
        key: key.clone(),
    });
    app.update();

    let failures = drain_messages::<Failed>(&mut app);
    assert_eq!(
        failures,
        vec![Failed {
            store: ghost,
            key,
            error: SecretError::BackendUnavailable,
        }]
    );
}

#[test]
fn secret_value_debug_redacts_plaintext_everywhere() {
    let plaintext = "super-sensitive-plaintext-99182736";
    let secret = Value::from(plaintext);
    let key = Key::try_from(("service", "account")).expect("valid key");
    let store = Entity::PLACEHOLDER;

    let set_request = SetRequest {
        store,
        key: key.clone(),
        value: secret.clone(),
    };
    let loaded = Loaded {
        store,
        key,
        value: Some(secret.clone()),
    };
    let outcome = Outcome {
        kind: OutcomeKind::Loaded,
        value: Some(secret.clone()),
        error: None,
    };

    for rendered in [
        format!("{secret:?}"),
        format!("{secret:#?}"),
        format!("{set_request:?}"),
        format!("{loaded:?}"),
        format!("{outcome:?}"),
    ] {
        assert!(
            !rendered.contains(plaintext),
            "plaintext leaked in Debug output: {rendered}"
        );
        assert!(
            rendered.contains("Value([REDACTED])"),
            "missing redaction marker in Debug output: {rendered}"
        );
    }
}

#[test]
fn secret_outcome_uses_sparse_set_storage_and_retires_on_next_frame() {
    assert_eq!(<Outcome as Component>::STORAGE_TYPE, StorageType::SparseSet);

    let (mut app, store) = memory_app();
    let key = Key::try_from(("svc", "acct")).expect("valid key");

    app.world_mut().write_message(SetRequest {
        store,
        key: key.clone(),
        value: Value::from("ephemeral"),
    });
    app.update();

    let outcomes: Vec<(&ChildOf, &Operation, &Outcome)> = app
        .world_mut()
        .query::<(&ChildOf, &Operation, &Outcome)>()
        .iter(app.world())
        .collect();
    assert_eq!(outcomes.len(), 1);
    assert_eq!(outcomes[0].0.parent(), store);
    assert_eq!(outcomes[0].1.kind, OperationKind::Set);
    assert_eq!(outcomes[0].2.kind, OutcomeKind::Stored);

    app.update();
    let remaining = app
        .world_mut()
        .query::<&Outcome>()
        .iter(app.world())
        .count();
    assert_eq!(remaining, 0);
}
