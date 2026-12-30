use bevy_app::App;
use ron::extensions::Extensions;
use vmux_manifest::RegistryPlugin;
use vmux_manifest::manifest::{FeatureManifest, ManifestPlugin};

use super::*;
use crate::flag::{Declaration, Value as ApiValue};
use crate::{
    ClearLocalFlagOverrideRequest, FlagClass, FlagLifecycle, FlagPlugin, FlagType, Key, Kind,
    SetLocalFlagOverrideRequest, Spec, State, Value,
};

struct GatedFeature;

impl GatedFeature {
    const SOURCE: &'static str = r#"(
        name: "gated_demo",
        flag: Some("demo.root"),
        flags: [
            (
                key: "demo.root",
                default: true,
                owner: "vmux",
                description: "Master gate for gated_demo",
            ),
            (
                key: "demo.page",
                class: Experiment,
                default: true,
                owner: "vmux",
                description: "Gate for demo page",
                requires: ["demo.root"],
            ),
            (
                key: "demo.command",
                class: Operational,
                default: false,
                owner: "vmux",
                description: "Kill switch for demo command",
                requires: ["demo.root"],
            ),
            (
                key: "demo.tool",
                class: Config,
                default: true,
                owner: "vmux",
                description: "Gate for demo tool",
                requires: ["demo.page"],
            ),
        ],
        pages: [
            (
                url: "vmux://demo/",
                title: "Demo",
                flag: Some("demo.page"),
            ),
            (
                url: "vmux://demo/inherited/",
                title: "Inherited",
            ),
        ],
        commands: [
            (
                id: "demo.run",
                label: "Run Demo",
                group: "Demo",
                flag: Some("demo.command"),
            ),
        ],
        tools: [
            (
                name: "demo_inspect",
                description: "Inspect demo state",
                input_schema: (type: Object),
                flag: Some("demo.tool"),
            ),
        ],
    )"#;
}

#[test]
fn manifest_parser_validates_flag_fields_description_and_requires() {
    let parsed = FeatureManifest::try_parse(GatedFeature::SOURCE).unwrap();
    assert_eq!(parsed.flag.as_deref(), Some("demo.root"));
    assert_eq!(parsed.flags[0].description, "Master gate for gated_demo");
    assert_eq!(parsed.flags[1].requires, vec!["demo.root"]);
    assert_eq!(parsed.pages[0].flag.as_deref(), Some("demo.page"));
    assert_eq!(parsed.commands[0].flag.as_deref(), Some("demo.command"));
    assert_eq!(parsed.tools[0].flag.as_deref(), Some("demo.tool"));

    for invalid in [
        r#"(flag: Some("Bad.Key"))"#,
        r#"(pages: [(url: "vmux://bad/", title: "Bad", flag: Some("Bad.Key"))])"#,
        r#"(commands: [(id: "bad", label: "Bad", group: "G", flag: Some("Bad.Key"))])"#,
        r#"(tools: [(name: "bad", description: "Bad", input_schema: (type: Object), flag: Some("Bad.Key"))])"#,
        r#"(flags: [(key: "a.self", default: true, requires: ["a.self"])])"#,
        r#"(flags: [(key: "a.bad", default: true, requires: ["Invalid.Parent"])])"#,
        r#"(flags: [(key: "a.dup", default: true, requires: ["b.parent", "b.parent"])])"#,
        r#"(flags: [
            (key: "cycle.a", default: true, requires: ["cycle.b"]),
            (key: "cycle.b", default: true, requires: ["cycle.a"]),
        ])"#,
    ] {
        assert!(
            FeatureManifest::try_parse(invalid).is_err(),
            "expected error for: {invalid}"
        );
    }
}

#[test]
fn manifest_flags_auto_register_and_reactively_gate_surfaces_without_restart() {
    let mut app = App::new();
    app.add_plugins((
        RegistryPlugin,
        ManifestPlugin::<GatedFeature>::from_source(GatedFeature::SOURCE),
        FlagPlugin,
        ManifestFlagGatePlugin,
    ));
    app.finish();
    app.cleanup();
    app.update();

    let registered = app
        .world_mut()
        .query::<(&Spec, &State)>()
        .iter(app.world())
        .map(|(def, state)| {
            (
                def.key.0.clone(),
                (def.kind, def.description.clone(), state.enabled),
            )
        })
        .collect::<BTreeMap<_, _>>();
    assert_eq!(registered.len(), 4);
    assert_eq!(
        registered["demo.root"],
        (Kind::Release, "Master gate for gated_demo".into(), true)
    );
    assert_eq!(
        registered["demo.page"],
        (Kind::Experiment, "Gate for demo page".into(), true)
    );
    assert_eq!(
        registered["demo.command"],
        (
            Kind::KillSwitch,
            "Kill switch for demo command".into(),
            false
        )
    );
    assert_eq!(
        registered["demo.tool"],
        (Kind::Dev, "Gate for demo tool".into(), true)
    );

    let snapshot = |world: &mut World| {
        let gate = world
            .query::<&ManifestCapabilityGate>()
            .single(world)
            .unwrap()
            .enabled;
        let surfaces = world
            .query::<&GatedSurface>()
            .iter(world)
            .map(|surface| ((surface.kind, surface.target.clone()), surface.enabled))
            .collect::<BTreeMap<_, _>>();
        (gate, surfaces)
    };

    let (gate, surfaces) = snapshot(app.world_mut());
    assert!(gate);
    assert!(surfaces[&(GatedSurfaceKind::Feature, "gated_demo".into())]);
    assert!(surfaces[&(GatedSurfaceKind::Page, "vmux://demo/".into())]);
    assert!(surfaces[&(GatedSurfaceKind::Page, "vmux://demo/inherited/".into())]);
    assert!(!surfaces[&(GatedSurfaceKind::Command, "demo.run".into())]);
    assert!(surfaces[&(GatedSurfaceKind::Tool, "demo_inspect".into())]);

    app.world_mut().write_message(SetLocalFlagOverrideRequest {
        key: Key::from("demo.command"),
        value: Value::Bool(true),
    });
    app.update();
    let (_, surfaces) = snapshot(app.world_mut());
    assert!(surfaces[&(GatedSurfaceKind::Command, "demo.run".into())]);

    app.world_mut().write_message(SetLocalFlagOverrideRequest {
        key: Key::from("demo.page"),
        value: Value::Bool(false),
    });
    app.update();
    let (gate, surfaces) = snapshot(app.world_mut());
    assert!(gate);
    assert!(!surfaces[&(GatedSurfaceKind::Page, "vmux://demo/".into())]);
    assert!(surfaces[&(GatedSurfaceKind::Page, "vmux://demo/inherited/".into())]);
    assert!(!surfaces[&(GatedSurfaceKind::Tool, "demo_inspect".into())]);

    app.world_mut().write_message(SetLocalFlagOverrideRequest {
        key: Key::from("demo.root"),
        value: Value::Bool(false),
    });
    app.update();
    let (gate, surfaces) = snapshot(app.world_mut());
    assert!(!gate);
    assert!(!surfaces[&(GatedSurfaceKind::Feature, "gated_demo".into())]);
    assert!(!surfaces[&(GatedSurfaceKind::Page, "vmux://demo/inherited/".into())]);
    assert!(!surfaces[&(GatedSurfaceKind::Command, "demo.run".into())]);
    assert!(!surfaces[&(GatedSurfaceKind::Tool, "demo_inspect".into())]);

    app.world_mut()
        .write_message(ClearLocalFlagOverrideRequest {
            key: Key::from("demo.root"),
        });
    app.world_mut()
        .write_message(ClearLocalFlagOverrideRequest {
            key: Key::from("demo.page"),
        });
    app.update();
    let (gate, surfaces) = snapshot(app.world_mut());
    assert!(gate);
    assert!(surfaces[&(GatedSurfaceKind::Page, "vmux://demo/".into())]);
    assert!(surfaces[&(GatedSurfaceKind::Tool, "demo_inspect".into())]);
    assert!(surfaces[&(GatedSurfaceKind::Command, "demo.run".into())]);
}

struct ConciseManifestFeature;

impl ConciseManifestFeature {
    const SOURCE: &'static str = r#"(
        name: "concise_demo",
        flags: [
            (
                key: "account.cloud",
                default: false,
                owner: "vmux",
                description: "Cloud account access",
                expiry: "2027-06-01T00:00:00Z",
            ),
            (
                key: "rollout.limit",
                default: 42,
                owner: "vmux",
                description: "Batch limit",
            ),
            (
                key: "release.channel",
                default: "canary",
                owner: "vmux",
                description: "Update channel",
            ),
        ],
        pages: [
            (
                url: "vmux://concise/",
                title: "Concise",
                flag: "account.cloud",
            ),
        ],
        commands: [
            (
                id: "concise.run",
                label: "Run Concise",
                group: "Concise",
                flag: "account.cloud",
            ),
        ],
        tools: [
            (
                name: "concise_tool",
                description: "Concise tool",
                input_schema: (type: Object),
                flag: "account.cloud",
            ),
        ],
    )"#;
}

#[test]
fn manifest_only_flag_registers_and_gates_surfaces() {
    let parsed = FeatureManifest::try_parse(ConciseManifestFeature::SOURCE)
        .expect("parse concise untagged manifest");
    assert_eq!(parsed.flags.len(), 3);

    assert_eq!(parsed.flags[0].key, "account.cloud");
    assert_eq!(parsed.flags[0].value_type, FlagType::Boolean);
    assert_eq!(parsed.flags[0].class, FlagClass::Release);
    assert_eq!(parsed.flags[0].lifecycle, FlagLifecycle::Temporary);
    assert_eq!(parsed.flags[0].default, ApiValue::Boolean(false));

    assert_eq!(parsed.flags[1].key, "rollout.limit");
    assert_eq!(parsed.flags[1].value_type, FlagType::Integer);
    assert_eq!(parsed.flags[1].class, FlagClass::Release);
    assert_eq!(parsed.flags[1].lifecycle, FlagLifecycle::Permanent);
    assert_eq!(parsed.flags[1].default, ApiValue::Integer(42));

    assert_eq!(parsed.flags[2].key, "release.channel");
    assert_eq!(parsed.flags[2].value_type, FlagType::String);
    assert_eq!(parsed.flags[2].class, FlagClass::Release);
    assert_eq!(parsed.flags[2].lifecycle, FlagLifecycle::Permanent);
    assert_eq!(parsed.flags[2].default, ApiValue::String("canary".into()));

    for invalid in [
        r#"(flags: [(key: "bad.type", type: Integer, default: false)])"#,
        r#"(flags: [(key: "bad.str", type: Boolean, default: "canary")])"#,
        r#"(flags: [(key: "bad.owner", default: false, expiry: "2027-06-01T00:00:00Z")])"#,
    ] {
        assert!(
            FeatureManifest::try_parse(invalid).is_err(),
            "expected validation error for: {invalid}"
        );
    }

    let mut app = App::new();
    app.add_plugins((
        RegistryPlugin,
        ManifestPlugin::<ConciseManifestFeature>::from_source(ConciseManifestFeature::SOURCE),
        FlagPlugin,
        ManifestFlagGatePlugin,
    ));
    app.finish();
    app.cleanup();
    app.update();

    let registered = app
        .world_mut()
        .query::<(&Spec, &State)>()
        .iter(app.world())
        .map(|(def, state)| {
            (
                def.key.0.clone(),
                (
                    def.kind,
                    def.default.clone(),
                    state.value.clone(),
                    state.enabled,
                ),
            )
        })
        .collect::<BTreeMap<_, _>>();
    assert_eq!(registered.len(), 3);
    assert_eq!(
        registered["account.cloud"],
        (Kind::Release, Value::Bool(false), Value::Bool(false), false)
    );
    assert_eq!(
        registered["rollout.limit"],
        (Kind::Release, Value::Int(42), Value::Int(42), true)
    );
    assert_eq!(
        registered["release.channel"],
        (
            Kind::Release,
            Value::String("canary".into()),
            Value::String("canary".into()),
            true,
        )
    );

    let read_surfaces = |world: &mut World| {
        world
            .query::<&GatedSurface>()
            .iter(world)
            .map(|surface| ((surface.kind, surface.target.clone()), surface.enabled))
            .collect::<BTreeMap<_, _>>()
    };

    let initial = read_surfaces(app.world_mut());
    assert!(!initial[&(GatedSurfaceKind::Page, "vmux://concise/".into())]);
    assert!(!initial[&(GatedSurfaceKind::Command, "concise.run".into())]);
    assert!(!initial[&(GatedSurfaceKind::Tool, "concise_tool".into())]);

    app.world_mut().write_message(SetLocalFlagOverrideRequest {
        key: Key::from("account.cloud"),
        value: Value::Bool(true),
    });
    app.update();

    let enabled = read_surfaces(app.world_mut());
    assert!(enabled[&(GatedSurfaceKind::Page, "vmux://concise/".into())]);
    assert!(enabled[&(GatedSurfaceKind::Command, "concise.run".into())]);
    assert!(enabled[&(GatedSurfaceKind::Tool, "concise_tool".into())]);

    app.world_mut()
        .write_message(ClearLocalFlagOverrideRequest {
            key: Key::from("account.cloud"),
        });
    app.update();

    let reset = read_surfaces(app.world_mut());
    assert!(!reset[&(GatedSurfaceKind::Page, "vmux://concise/".into())]);
    assert!(!reset[&(GatedSurfaceKind::Command, "concise.run".into())]);
    assert!(!reset[&(GatedSurfaceKind::Tool, "concise_tool".into())]);
}

#[test]
fn untagged_flag_value_roundtrips_cleanly_in_ron_and_json() {
    let cases = [
        (Value::Bool(false), "false", "false"),
        (Value::Bool(true), "true", "true"),
        (Value::Int(42), "42", "42"),
        (Value::Int(-7), "-7", "-7"),
        (Value::String("canary".into()), "\"canary\"", "\"canary\""),
    ];
    for (value, expected_ron, expected_json) in cases {
        let encoded_ron = ron::to_string(&value).expect("serialize Value to RON");
        assert_eq!(encoded_ron, expected_ron);
        let decoded_ron: Value = ron::from_str(&encoded_ron).expect("deserialize Value from RON");
        assert_eq!(decoded_ron, value);

        let encoded_json = serde_json::to_string(&value).expect("serialize Value to JSON");
        assert_eq!(encoded_json, expected_json);
        let decoded_json: Value =
            serde_json::from_str(&encoded_json).expect("deserialize Value from JSON");
        assert_eq!(decoded_json, value);
    }

    let manifest =
        FeatureManifest::try_parse(ConciseManifestFeature::SOURCE).expect("parse concise manifest");
    let json_catalog =
        serde_json::to_string(&manifest.flags).expect("serialize Declaration catalog to JSON");
    let roundtrip_json: Vec<Declaration> =
        serde_json::from_str(&json_catalog).expect("deserialize Declaration catalog from JSON");
    assert_eq!(roundtrip_json, manifest.flags);
    assert!(json_catalog.contains("\"default\":false"));
    assert!(json_catalog.contains("\"default\":42"));
    assert!(json_catalog.contains("\"default\":\"canary\""));

    let ron_catalog =
        ron::to_string(&manifest.flags).expect("serialize Declaration catalog to RON");
    let roundtrip_ron: Vec<Declaration> = ron::Options::default()
        .with_default_extension(Extensions::IMPLICIT_SOME)
        .from_str(&ron_catalog)
        .expect("deserialize Declaration catalog from RON");
    assert_eq!(roundtrip_ron, manifest.flags);
}
