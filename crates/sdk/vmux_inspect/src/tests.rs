use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::reflect::{AppTypeRegistry, ReflectComponent, ReflectResource};
use bevy_reflect::Reflect;
use vmux_ecs::Uuid;
use vmux_feature::manifest::{CompositionPlugin, FeatureManifestSource, FeaturePlugin, Profile};

use crate::{
    DeclaredPlugin, InspectProbePlugin, InspectWatchers, PluginGraphCatalog, RedactionRegistry,
    WorldInspectQuery, detail, diff, graph, has_active_watchers, snapshot, world,
};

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

impl FeatureManifestSource for SampleFeature {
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
        CompositionPlugin(Profile::new("desktop").permission("inspect.read")),
        FeaturePlugin::<SampleFeature>::default(),
    ));
    app.init_resource::<AppTypeRegistry>();
    {
        let mut registry = app.world().resource::<AppTypeRegistry>().write();
        registry.register::<PublicNote>();
        registry.register::<AccountCredential>();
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

#[test]
fn watchers_gate_stays_inactive_until_attached() {
    let mut app = build_app();
    assert!(!app.world().resource::<InspectWatchers>().is_active());
    app.world_mut().resource_mut::<InspectWatchers>().attach();
    assert!(app.world().resource::<InspectWatchers>().is_active());
    app.world_mut().resource_mut::<InspectWatchers>().detach();
    assert!(!app.world().resource::<InspectWatchers>().is_active());

    let mut run_count = 0u32;
    #[derive(Resource, Default)]
    struct Counter(u32);
    app.init_resource::<Counter>();
    app.add_systems(
        Update,
        (|mut counter: ResMut<Counter>| counter.0 += 1).run_if(has_active_watchers),
    );
    app.update();
    run_count += app.world().resource::<Counter>().0;
    assert_eq!(run_count, 0);
    app.world_mut().resource_mut::<InspectWatchers>().attach();
    app.update();
    assert_eq!(app.world().resource::<Counter>().0, 1);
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

    let redaction = app.world().resource::<RedactionRegistry>().clone();
    let entity_detail = detail::read_entity(app.world(), entity, &redaction).unwrap();

    let note = entity_detail
        .components
        .iter()
        .find(|row| row.short_name == "PublicNote")
        .unwrap();
    assert!(note.reflected);
    assert!(note.redacted);
    assert!(note.value_json.contains("\"visible\""));
    assert!(note.value_json.contains("42"));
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

    let resource = detail::read_resource(app.world(), "SampleSettings", &redaction).unwrap();
    assert!(resource.reflected);
    assert!(resource.redacted);
    assert!(resource.value_json.contains("\"dark\""));
    assert!(!resource.value_json.contains("super-secret-session"));
}

#[test]
fn plugin_graph_combines_profile_declared_plugins_and_feature_manifests() {
    let mut app = build_app();
    app.world_mut()
        .resource_mut::<PluginGraphCatalog>()
        .set(vec![DeclaredPlugin {
            option: "layout",
            feature: "layout",
            compiled: true,
            enabled: true,
            plugins: &["vmux_layout::LayoutPlugin"],
            presets: &["desktop"],
            requires: &["ecs"],
            source_file: "crates/product/vmux_app/src/plugin.rs",
            source_line: 60,
        }]);

    let graph_snapshot = graph::read(app.world());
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
    let redaction = app.world().resource::<RedactionRegistry>().clone();

    let page = world::read_page(
        app.world(),
        &WorldInspectQuery {
            search: "Pane".to_string(),
            limit: 10,
            ..Default::default()
        },
        &redaction,
    );
    assert_eq!(page.total_matching, 1);
    assert_eq!(page.entities[0].name, "ParentPane");
    assert_eq!(page.entities[0].child_count, 1);

    let child_detail = detail::read_entity(app.world(), child, &redaction).unwrap();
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

    let first = snapshot::capture_into_world(app.world_mut(), Some("before".into())).unwrap();

    app.world_mut().get_mut::<PublicNote>(entity).unwrap().title = "after".to_string();
    app.world_mut()
        .spawn((Name::new("Added"), Uuid("added-2".to_string())));
    let second = snapshot::capture_into_world(app.world_mut(), Some("after".into())).unwrap();

    let before_data = snapshot::find_payload(app.world_mut(), &first.id).unwrap();
    let after_data = snapshot::find_payload(app.world_mut(), &second.id).unwrap();
    let result = diff::compute(&before_data, &after_data);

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

    assert!(snapshot::set_pinned(app.world_mut(), &first.id, true).unwrap());
    assert!(snapshot::set_pinned(app.world_mut(), &second.id, true).unwrap());
    for idx in 0..10 {
        snapshot::capture_into_world(app.world_mut(), Some(format!("extra-{idx}"))).unwrap();
    }
    let retained = snapshot::list(app.world_mut());
    assert_eq!(retained.len(), snapshot::MAX_SNAPSHOTS);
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
