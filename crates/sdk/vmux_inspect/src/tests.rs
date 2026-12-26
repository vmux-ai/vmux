use bevy_app::App;
use bevy_ecs::component::Mutable;
use bevy_ecs::prelude::*;
use bevy_ecs::reflect::{AppTypeRegistry, ReflectComponent, ReflectResource};
use bevy_reflect::Reflect;
use vmux_api::inspect::{MutationActor, TraceBoundary, WorldInspectQuery};
use vmux_ecs::Uuid;
use vmux_feature::manifest::{CompositionPlugin, FeaturePlugin, Profile};

use crate::{
    DeclaredPlugin, INSPECT_MUTATE_PERMISSION, InspectDiffPrepareRequest, InspectDiffPrepared,
    InspectEntityRequest, InspectEntityResponse, InspectGraphRequest, InspectGraphResponse,
    InspectMutateComponentRequest, InspectMutateComponentResponse, InspectMutationUnlockRequest,
    InspectMutationUnlockResponse, InspectProbePlugin, InspectProjection, InspectResourceRequest,
    InspectResourceResponse, InspectRollbackMutationRequest, InspectRollbackMutationResponse,
    InspectSnapshotCaptureRequest, InspectSnapshotCaptured, InspectSnapshotPinRequest,
    InspectSnapshotsListRequest, InspectSnapshotsListed, InspectSubscription,
    InspectTraceControlRequest, InspectTraceQueryRequest, InspectTraceQueryResponse,
    InspectWatchers, InspectWorldRequest, InspectWorldResponse, MAX_SNAPSHOTS, MAX_TRACE_ENTRIES,
    MutationPolicy, PluginGraphCatalog, SnapshotRecord, TraceRecordRequest, TraceRing, diff,
};

#[derive(Component, Reflect)]
#[reflect(Component)]
struct EditableCounter {
    label: String,
    count: u32,
}

#[derive(Component, Reflect)]
#[reflect(Component)]
struct PublicNote {
    title: String,
    token_count: u32,
    api_key: String,
}

#[derive(Component, Reflect)]
#[reflect(Component)]
struct AccountCredential {
    access_token: String,
}

#[derive(Component)]
struct OpaqueMarker(#[allow(dead_code)] u64);

#[derive(Resource, Reflect)]
#[reflect(Resource)]
struct SampleSettings {
    theme: String,
    session_key: String,
}

struct SampleFeature;

impl SampleFeature {
    const SOURCE: &'static str = r#"(
        metadata: Some((
            id: "example.sample",
            version: "1.0.0",
            provides: ["sample.service"],
            targets: ["desktop"],
        )),
        pages: [(url: "vmux://sample/", title: "Sample")],
    )"#;
}

fn build_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        InspectProbePlugin,
        vmux_feature::RegistryPlugin,
        CompositionPlugin(Profile::new("desktop").permission("inspect.read")),
        FeaturePlugin::<SampleFeature>::from_source(SampleFeature::SOURCE),
    ));
    app.init_resource::<AppTypeRegistry>();
    {
        let mut registry = app.world().resource::<AppTypeRegistry>().write();
        registry.register::<PublicNote>();
        registry.register::<AccountCredential>();
        registry.register::<EditableCounter>();
        registry.register::<SampleSettings>();
        registry.register::<Name>();
    }
    app.insert_resource(SampleSettings {
        theme: "dark".to_string(),
        session_key: "super-secret-session".to_string(),
    });
    app.finish();
    app.cleanup();
    app
}

fn with_singleton_mut<T: Component<Mutability = Mutable>>(app: &mut App, f: impl FnOnce(&mut T)) {
    let world = app.world_mut();
    f(&mut world.query::<&mut T>().single_mut(world).unwrap());
}

fn read_singleton<T: Component, R>(app: &mut App, f: impl FnOnce(&T) -> R) -> R {
    let world = app.world_mut();
    f(world.query::<&T>().single(world).unwrap())
}

#[test]
fn watchers_gate_stays_inactive_until_attached() {
    let mut app = build_app();
    let sub = app
        .world_mut()
        .spawn((
            InspectSubscription {
                dirty: true,
                ..Default::default()
            },
            InspectProjection::default(),
        ))
        .id();

    app.update();
    assert_eq!(
        app.world().get::<InspectProjection>(sub).unwrap().revision,
        0
    );

    with_singleton_mut::<InspectWatchers>(&mut app, |w| w.count += 1);
    app.update();
    assert_eq!(
        app.world().get::<InspectProjection>(sub).unwrap().revision,
        1
    );

    with_singleton_mut::<InspectWatchers>(&mut app, |w| w.count -= 1);
    assert_eq!(
        read_singleton::<InspectWatchers, _>(&mut app, |w| w.count),
        0
    );
}

#[test]
fn redaction_hides_sensitive_types_and_fields_while_allowing_safe_metadata() {
    let mut app = build_app();
    let entity = app
        .world_mut()
        .spawn((
            Name::new("SecretTest"),
            PublicNote {
                title: "visible".to_string(),
                token_count: 42,
                api_key: "sk-live-secret".to_string(),
            },
            AccountCredential {
                access_token: "raw-bearer-value".to_string(),
            },
            OpaqueMarker(7),
        ))
        .id();

    app.world_mut().write_message(InspectEntityRequest {
        correlation_id: 1,
        entity: entity.to_bits(),
    });
    app.world_mut().write_message(InspectResourceRequest {
        correlation_id: 2,
        name: "SampleSettings".to_string(),
    });
    app.update();

    let entity_detail = app
        .world_mut()
        .resource_mut::<bevy_ecs::message::Messages<InspectEntityResponse>>()
        .drain()
        .next()
        .and_then(|resp| resp.detail)
        .unwrap();

    let note = entity_detail
        .components
        .iter()
        .find(|row| row.short_name == "PublicNote")
        .unwrap();
    assert!(note.reflected);
    assert!(note.redacted);
    assert!(note.value_json.contains("\"visible\""));
    assert!(note.value_json.contains("42"));
    let name_comp = entity_detail
        .components
        .iter()
        .find(|c| c.short_name == "Name")
        .expect("Name component present");
    assert_eq!(name_comp.value_json, "\"SecretTest\"");
    assert!(!note.value_json.contains("sk-live-secret"));
    assert!(note.value_json.contains("[REDACTED]"));

    let cred = entity_detail
        .components
        .iter()
        .find(|row| row.short_name == "AccountCredential")
        .unwrap();
    assert!(cred.redacted);
    assert!(!cred.value_json.contains("raw-bearer-value"));

    let opaque = entity_detail
        .components
        .iter()
        .find(|row| row.short_name == "OpaqueMarker")
        .unwrap();
    assert!(!opaque.reflected);
    assert!(!opaque.redacted);
    assert!(opaque.value_json.is_empty());

    let resource = app
        .world_mut()
        .resource_mut::<bevy_ecs::message::Messages<InspectResourceResponse>>()
        .drain()
        .next()
        .and_then(|resp| resp.detail)
        .unwrap();
    assert!(resource.reflected);
    assert!(resource.redacted);
    assert!(resource.value_json.contains("\"dark\""));
    assert!(!resource.value_json.contains("super-secret-session"));
}

#[test]
fn plugin_graph_combines_profile_declared_plugins_and_feature_manifests() {
    let mut app = build_app();
    with_singleton_mut::<PluginGraphCatalog>(&mut app, |catalog| {
        catalog.entries = vec![DeclaredPlugin {
            option: "layout",
            feature: "layout",
            compiled: true,
            enabled: true,
            plugins: &["vmux_layout::LayoutPlugin"],
            presets: &["desktop"],
            requires: &["ecs"],
            source_file: "crates/product/vmux_app/src/plugin.rs",
            source_line: 60,
        }];
    });

    app.world_mut()
        .write_message(InspectGraphRequest { correlation_id: 7 });
    app.update();

    let graph_snapshot = app
        .world_mut()
        .resource_mut::<bevy_ecs::message::Messages<InspectGraphResponse>>()
        .drain()
        .next()
        .unwrap()
        .graph;
    assert_eq!(graph_snapshot.profile.target, "desktop");
    assert_eq!(graph_snapshot.profile.permissions, vec!["inspect.read"]);
    assert!(
        graph_snapshot
            .plugins
            .iter()
            .any(|row| row.id == "layout" && row.enabled)
    );
    assert!(
        graph_snapshot
            .plugins
            .iter()
            .any(|row| row.id == "example.sample" && row.pages == vec!["vmux://sample/"])
    );
}

#[test]
fn world_reader_paginates_entities_and_exposes_relationships() {
    let mut app = build_app();
    let parent = app.world_mut().spawn(Name::new("ParentPane")).id();
    let child = app
        .world_mut()
        .spawn((Name::new("ChildTab"), ChildOf(parent)))
        .id();

    app.world_mut().write_message(InspectWorldRequest {
        correlation_id: 10,
        query: WorldInspectQuery {
            search: "Pane".to_string(),
            limit: 10,
            ..Default::default()
        },
    });
    app.world_mut().write_message(InspectEntityRequest {
        correlation_id: 11,
        entity: child.to_bits(),
    });
    app.update();

    let page = app
        .world_mut()
        .resource_mut::<bevy_ecs::message::Messages<InspectWorldResponse>>()
        .drain()
        .next()
        .unwrap()
        .page;
    assert_eq!(page.total_matching, 1);
    assert_eq!(page.entities[0].name, "ParentPane");
    assert_eq!(page.entities[0].child_count, 1);

    let child_detail = app
        .world_mut()
        .resource_mut::<bevy_ecs::message::Messages<InspectEntityResponse>>()
        .drain()
        .next()
        .and_then(|resp| resp.detail)
        .unwrap();
    assert!(
        child_detail
            .relationships
            .iter()
            .any(|link| link.relation == "ChildOf" && link.target == parent.to_bits())
    );
}

#[test]
fn snapshot_store_enforces_limits_and_diff_detects_changes() {
    let mut app = build_app();
    let entity = app
        .world_mut()
        .spawn((
            Name::new("Tracked"),
            Uuid("tracked-1".to_string()),
            PublicNote {
                title: "before".to_string(),
                token_count: 1,
                api_key: "secret-a".to_string(),
            },
        ))
        .id();

    app.world_mut()
        .write_message(InspectSnapshotCaptureRequest {
            correlation_id: 1,
            label: Some("before".into()),
        });
    app.update();
    let first = app
        .world_mut()
        .resource_mut::<bevy_ecs::message::Messages<InspectSnapshotCaptured>>()
        .drain()
        .next()
        .unwrap()
        .result
        .unwrap();

    app.world_mut().get_mut::<PublicNote>(entity).unwrap().title = "after".to_string();
    app.world_mut()
        .spawn((Name::new("Added"), Uuid("added-2".to_string())));

    app.world_mut()
        .write_message(InspectSnapshotCaptureRequest {
            correlation_id: 2,
            label: Some("after".into()),
        });
    app.update();
    let second = app
        .world_mut()
        .resource_mut::<bevy_ecs::message::Messages<InspectSnapshotCaptured>>()
        .drain()
        .next()
        .unwrap()
        .result
        .unwrap();

    app.world_mut().write_message(InspectDiffPrepareRequest {
        correlation_id: 3,
        before_id: first.id.clone(),
        after_id: Some(second.id.clone()),
        live: false,
    });
    app.update();
    let (before_data, after_data) = app
        .world_mut()
        .resource_mut::<bevy_ecs::message::Messages<InspectDiffPrepared>>()
        .drain()
        .next()
        .unwrap()
        .result
        .unwrap();
    let result = diff::SnapshotDiffer {
        before: &before_data,
        after: &after_data,
    }
    .compute();

    assert_eq!(result.added_entities.len(), 1);
    assert_eq!(result.added_entities[0].name, "Added");
    assert_eq!(result.modified_entities.len(), 1);
    assert_eq!(result.modified_entities[0].name, "Tracked");
    assert!(
        !result.modified_entities[0].components[0]
            .after_json
            .as_deref()
            .unwrap_or_default()
            .contains("secret-a")
    );

    app.world_mut().write_message(InspectSnapshotPinRequest {
        correlation_id: 4,
        id: first.id.clone(),
        pinned: true,
    });
    app.world_mut().write_message(InspectSnapshotPinRequest {
        correlation_id: 5,
        id: second.id.clone(),
        pinned: true,
    });
    app.update();

    for idx in 0..10 {
        app.world_mut()
            .write_message(InspectSnapshotCaptureRequest {
                correlation_id: 100 + idx,
                label: Some(format!("extra-{idx}")),
            });
        app.update();
    }
    app.world_mut().write_message(InspectSnapshotsListRequest {
        correlation_id: 999,
    });
    app.update();
    let retained = app
        .world_mut()
        .resource_mut::<bevy_ecs::message::Messages<InspectSnapshotsListed>>()
        .drain()
        .next()
        .unwrap()
        .snapshots;
    assert_eq!(retained.len(), MAX_SNAPSHOTS);
    assert!(
        retained
            .iter()
            .any(|snap| snap.id == first.id && snap.pinned)
    );
    assert!(
        retained
            .iter()
            .any(|snap| snap.id == second.id && snap.pinned)
    );
}

#[test]
fn trace_tap_is_idle_when_off_redacts_secrets_and_enforces_ring_bounds() {
    let mut app = build_app();
    app.world_mut().write_message(TraceRecordRequest {
        boundary: TraceBoundary::UiToHost,
        type_name: "TestEvent".into(),
        summary: "ignored while off".into(),
        entity: None,
        correlation_id: None,
        producer: "UI".into(),
        consumer: "Host".into(),
        byte_size: 16,
    });
    app.update();
    assert!(read_singleton::<TraceRing, _>(&mut app, |r| r
        .entries
        .is_empty()));

    app.world_mut().write_message(InspectTraceControlRequest {
        correlation_id: 1,
        recording: Some(true),
        clear: false,
    });
    app.update();

    app.world_mut().write_message(TraceRecordRequest {
        boundary: TraceBoundary::EcsMessage,
        type_name: "AccountSecretToken".into(),
        summary: "raw secret value".into(),
        entity: Some(42),
        correlation_id: Some(7),
        producer: "Account".into(),
        consumer: "Auth".into(),
        byte_size: 32,
    });
    app.world_mut().write_message(TraceRecordRequest {
        boundary: TraceBoundary::ServiceIpc,
        type_name: "ClientMessage::Status".into(),
        summary: "status ping".into(),
        entity: None,
        correlation_id: Some(8),
        producer: "Desktop".into(),
        consumer: "Service".into(),
        byte_size: 8,
    });
    app.update();

    app.world_mut().write_message(InspectTraceQueryRequest {
        correlation_id: 2,
        query: vmux_api::inspect::TraceQuery::default(),
    });
    app.update();

    let page = app
        .world_mut()
        .resource_mut::<bevy_ecs::message::Messages<InspectTraceQueryResponse>>()
        .drain()
        .next()
        .unwrap()
        .page;
    assert!(page.recording);
    assert_eq!(page.entries.len(), 2);
    let redacted = page
        .entries
        .iter()
        .find(|e| e.type_name == "AccountSecretToken")
        .unwrap();
    assert!(redacted.redacted);
    assert_eq!(redacted.summary, "[REDACTED]");

    for idx in 0..(MAX_TRACE_ENTRIES + 50) {
        app.world_mut().write_message(TraceRecordRequest {
            boundary: TraceBoundary::EcsMessage,
            type_name: "Tick".into(),
            summary: format!("tick {idx}"),
            entity: None,
            correlation_id: None,
            producer: "P".into(),
            consumer: "C".into(),
            byte_size: 4,
        });
    }
    app.world_mut().write_message(InspectTraceQueryRequest {
        correlation_id: 3,
        query: vmux_api::inspect::TraceQuery::default(),
    });
    app.update();
    let bounded = app
        .world_mut()
        .resource_mut::<bevy_ecs::message::Messages<InspectTraceQueryResponse>>()
        .drain()
        .next()
        .unwrap()
        .page;
    assert_eq!(
        read_singleton::<TraceRing, _>(&mut app, |r| r.entries.len()),
        MAX_TRACE_ENTRIES
    );
    assert!(bounded.dropped_count >= 50);
}

#[test]
fn mutation_refuses_release_mode_and_locked_session_with_audit_entries() {
    let mut app = App::new();
    app.add_plugins((
        InspectProbePlugin,
        CompositionPlugin(
            Profile::new("desktop")
                .permission("inspect.read")
                .permission(INSPECT_MUTATE_PERMISSION)
                .capability(INSPECT_MUTATE_PERMISSION),
        ),
    ));
    app.init_resource::<AppTypeRegistry>();
    app.world()
        .resource::<AppTypeRegistry>()
        .write()
        .register::<EditableCounter>();
    app.finish();
    app.cleanup();

    let entity = app
        .world_mut()
        .spawn((
            Name::new("Counter"),
            EditableCounter {
                label: "init".into(),
                count: 1,
            },
        ))
        .id();

    with_singleton_mut::<MutationPolicy>(&mut app, |p| p.build_enabled = false);
    app.world_mut()
        .write_message(InspectGraphRequest { correlation_id: 1 });
    app.world_mut().write_message(InspectMutationUnlockRequest {
        correlation_id: 2,
        unlocked: true,
        actor: MutationActor::Human,
    });
    app.world_mut()
        .write_message(InspectMutateComponentRequest {
            correlation_id: 3,
            entity: entity.to_bits(),
            component_name: "EditableCounter".into(),
            field_path: String::new(),
            new_value_json: r#"{"label":"hack","count":9}"#.into(),
            actor: MutationActor::Agent,
        });
    app.update();

    let graph = app
        .world_mut()
        .resource_mut::<bevy_ecs::message::Messages<InspectGraphResponse>>()
        .drain()
        .next()
        .unwrap()
        .graph;
    assert!(
        !graph
            .profile
            .permissions
            .contains(&INSPECT_MUTATE_PERMISSION.to_string())
    );
    assert!(
        !graph
            .profile
            .capabilities
            .contains(&INSPECT_MUTATE_PERMISSION.to_string())
    );

    let unlock = app
        .world_mut()
        .resource_mut::<bevy_ecs::message::Messages<InspectMutationUnlockResponse>>()
        .drain()
        .next()
        .unwrap();
    assert!(!unlock.unlocked);
    assert!(!unlock.allowed);

    let mutated = app
        .world_mut()
        .resource_mut::<bevy_ecs::message::Messages<InspectMutateComponentResponse>>()
        .drain()
        .next()
        .unwrap();
    assert!(mutated.result.is_err());
    assert_eq!(app.world().get::<EditableCounter>(entity).unwrap().count, 1);

    with_singleton_mut::<MutationPolicy>(&mut app, |p| p.build_enabled = true);
    app.world_mut()
        .write_message(InspectMutateComponentRequest {
            correlation_id: 4,
            entity: entity.to_bits(),
            component_name: "EditableCounter".into(),
            field_path: String::new(),
            new_value_json: r#"{"count":2}"#.into(),
            actor: MutationActor::Human,
        });
    app.update();
    let locked_resp = app
        .world_mut()
        .resource_mut::<bevy_ecs::message::Messages<InspectMutateComponentResponse>>()
        .drain()
        .next()
        .unwrap();
    assert!(locked_resp.result.is_err());

    let audits = read_singleton::<TraceRing, _>(&mut app, |r| {
        r.entries
            .iter()
            .filter(|e| e.boundary == TraceBoundary::InspectorMutation)
            .count()
    });
    assert_eq!(audits, 3);
}

#[test]
fn mutation_applies_reflected_edit_captures_snapshot_and_rolls_back() {
    let mut app = build_app();
    let entity = app
        .world_mut()
        .spawn((
            Name::new("Mutable"),
            EditableCounter {
                label: "before".into(),
                count: 10,
            },
            PublicNote {
                title: "note".into(),
                token_count: 1,
                api_key: "sk-secret".into(),
            },
        ))
        .id();

    app.world_mut().write_message(InspectMutationUnlockRequest {
        correlation_id: 1,
        unlocked: true,
        actor: MutationActor::Human,
    });
    app.update();

    app.world_mut()
        .write_message(InspectMutateComponentRequest {
            correlation_id: 2,
            entity: entity.to_bits(),
            component_name: "PublicNote".into(),
            field_path: String::new(),
            new_value_json: r#"{"title":"nope"}"#.into(),
            actor: MutationActor::Human,
        });
    app.world_mut()
        .write_message(InspectMutateComponentRequest {
            correlation_id: 3,
            entity: entity.to_bits(),
            component_name: "EditableCounter".into(),
            field_path: String::new(),
            new_value_json: r#"{"label":"after","count":42}"#.into(),
            actor: MutationActor::Human,
        });
    app.update();

    let responses: Vec<_> = app
        .world_mut()
        .resource_mut::<bevy_ecs::message::Messages<InspectMutateComponentResponse>>()
        .drain()
        .collect();
    assert!(responses[0].result.is_err());
    let record = responses[1]
        .result
        .as_ref()
        .expect("mutation should succeed");
    assert_eq!(
        app.world().get::<EditableCounter>(entity).unwrap().label,
        "after"
    );
    assert_eq!(
        app.world().get::<EditableCounter>(entity).unwrap().count,
        42
    );

    let has_snapshot = app
        .world_mut()
        .query::<&SnapshotRecord>()
        .iter(app.world())
        .any(|snap| snap.id == record.snapshot_id);
    assert!(has_snapshot);

    app.world_mut()
        .write_message(InspectRollbackMutationRequest {
            correlation_id: 4,
            mutation_id: record.mutation_id.clone(),
            actor: MutationActor::Human,
        });
    app.update();
    let rollback = app
        .world_mut()
        .resource_mut::<bevy_ecs::message::Messages<InspectRollbackMutationResponse>>()
        .drain()
        .next()
        .unwrap();
    assert!(rollback.result.is_ok());
    assert_eq!(
        app.world().get::<EditableCounter>(entity).unwrap().label,
        "before"
    );
    assert_eq!(
        app.world().get::<EditableCounter>(entity).unwrap().count,
        10
    );

    let audit_count = read_singleton::<TraceRing, _>(&mut app, |r| {
        r.entries
            .iter()
            .filter(|e| e.boundary == TraceBoundary::InspectorMutation)
            .count()
    });
    assert_eq!(audit_count, 4);
}

#[derive(Component, Reflect, Debug, PartialEq)]
#[reflect(Component)]
struct RichEditable {
    text: String,
    count: u32,
    tag: Option<String>,
    items: Vec<u32>,
    flag: u8,
    linked: Entity,
}

#[test]
fn mutation_rollback_restores_long_strings_and_structs_with_unsupported_sibling_fields() {
    let mut app = build_app();
    app.world()
        .resource::<AppTypeRegistry>()
        .write()
        .register::<RichEditable>();
    let other = app.world_mut().spawn(Name::new("Linked")).id();
    let long_text = "x".repeat(6000);
    let entity = app
        .world_mut()
        .spawn((
            Name::new("Rich"),
            RichEditable {
                text: long_text.clone(),
                count: 7,
                tag: Some("keep-me".into()),
                items: vec![1, 2, 3],
                flag: 9,
                linked: other,
            },
        ))
        .id();

    app.world_mut().write_message(InspectMutationUnlockRequest {
        correlation_id: 1,
        unlocked: true,
        actor: MutationActor::Human,
    });
    app.update();

    app.world_mut()
        .write_message(InspectMutateComponentRequest {
            correlation_id: 2,
            entity: entity.to_bits(),
            component_name: "RichEditable".into(),
            field_path: "text".into(),
            new_value_json: r#""short""#.into(),
            actor: MutationActor::Human,
        });
    app.update();
    let record = app
        .world_mut()
        .resource_mut::<bevy_ecs::message::Messages<InspectMutateComponentResponse>>()
        .drain()
        .next()
        .unwrap()
        .result
        .expect("long string mutation should succeed");
    assert_eq!(
        app.world().get::<RichEditable>(entity).unwrap().text,
        "short"
    );

    app.world_mut()
        .write_message(InspectRollbackMutationRequest {
            correlation_id: 3,
            mutation_id: record.mutation_id,
            actor: MutationActor::Human,
        });
    app.update();
    let rollback = app
        .world_mut()
        .resource_mut::<bevy_ecs::message::Messages<InspectRollbackMutationResponse>>()
        .drain()
        .next()
        .unwrap();
    assert!(rollback.result.is_ok(), "{:?}", rollback.result);
    assert_eq!(
        app.world().get::<RichEditable>(entity).unwrap(),
        &RichEditable {
            text: long_text,
            count: 7,
            tag: Some("keep-me".into()),
            items: vec![1, 2, 3],
            flag: 9,
            linked: other,
        }
    );
}

#[derive(Resource, Default)]
struct CapturedCounter {
    seen_target: usize,
}

fn count_captured_snapshots(
    mut reader: MessageReader<InspectSnapshotCaptured>,
    mut counter: ResMut<CapturedCounter>,
) {
    for msg in reader.read() {
        if msg.correlation_id == 777 {
            counter.seen_target += 1;
        }
    }
}

#[test]
fn finalize_mutations_does_not_redeliver_prior_snapshot_captured_messages() {
    let mut app = build_app();
    app.init_resource::<CapturedCounter>();
    app.add_systems(
        bevy_app::Update,
        count_captured_snapshots.after(crate::InspectProbeUpdateSet),
    );
    let entity = app
        .world_mut()
        .spawn((
            Name::new("Mutable"),
            EditableCounter {
                label: "before".into(),
                count: 1,
            },
        ))
        .id();

    app.world_mut()
        .write_message(InspectSnapshotCaptureRequest {
            correlation_id: 777,
            label: Some("prior".into()),
        });
    app.world_mut().write_message(InspectMutationUnlockRequest {
        correlation_id: 1,
        unlocked: true,
        actor: MutationActor::Human,
    });
    app.update();
    assert_eq!(app.world().resource::<CapturedCounter>().seen_target, 1);

    app.world_mut()
        .write_message(InspectMutateComponentRequest {
            correlation_id: 2,
            entity: entity.to_bits(),
            component_name: "EditableCounter".into(),
            field_path: "count".into(),
            new_value_json: "99".into(),
            actor: MutationActor::Human,
        });
    app.update();
    assert_eq!(
        app.world().get::<EditableCounter>(entity).unwrap().count,
        99
    );
    assert_eq!(
        app.world().resource::<CapturedCounter>().seen_target,
        1,
        "unrelated prior-frame InspectSnapshotCaptured was re-delivered"
    );
}

#[derive(Component)]
struct PublicNoteExtra;
#[derive(Component)]
struct Alpha1;
#[derive(Component)]
struct Alpha2;
#[derive(Component)]
struct Alpha3;
#[derive(Component)]
struct Alpha4;
#[derive(Component)]
struct Alpha5;
#[derive(Component)]
struct Alpha6;
#[derive(Component)]
struct Alpha7;
#[derive(Component)]
struct Alpha8;
#[derive(Component)]
struct ZetaMarker;

#[test]
fn component_filter_matches_exact_short_name_and_summary_keeps_all_components() {
    let mut app = build_app();
    app.world_mut().spawn((
        Name::new("ExactHolder"),
        PublicNote {
            title: "exact".into(),
            token_count: 1,
            api_key: String::new(),
        },
        Alpha1,
        Alpha2,
        Alpha3,
        Alpha4,
        Alpha5,
        Alpha6,
        Alpha7,
        Alpha8,
        ZetaMarker,
    ));
    app.world_mut()
        .spawn((Name::new("SubstringOnly"), PublicNoteExtra));

    app.world_mut().write_message(InspectWorldRequest {
        correlation_id: 42,
        query: WorldInspectQuery {
            component_filter: Some("PublicNote".into()),
            limit: 10,
            ..Default::default()
        },
    });
    app.update();

    let page = app
        .world_mut()
        .resource_mut::<bevy_ecs::message::Messages<InspectWorldResponse>>()
        .drain()
        .next()
        .unwrap()
        .page;
    assert_eq!(page.total_matching, 1);
    assert!(page.summary.archetype_count <= page.summary.entity_count);
    assert_eq!(page.entities[0].name, "ExactHolder");
    let components = &page.entities[0].components;
    assert!(components.iter().any(|c| c == "PublicNote"));
    assert!(components.iter().any(|c| c == "ZetaMarker"));
}
