use bevy_app::App;
use vmux_flag::{
    ClearLocalFlagOverrideRequest, FlagDefinition, FlagKey, FlagKind, FlagPlugin, FlagState,
    FlagValue, SetLocalFlagOverrideRequest,
};

use super::*;
use crate::manifest::{FeatureManifest, FeatureManifestSource, FeaturePlugin};

struct GatedFeature;

impl FeatureManifestSource for GatedFeature {
    const SOURCE: &'static str = r#"(
        name: "gated_demo",
        flag: Some("demo.root"),
        flags: [
            (
                key: "demo.root",
                type: Boolean,
                class: Release,
                default: Boolean(true),
                owner: "vmux",
                description: "Master gate for gated_demo",
            ),
            (
                key: "demo.page",
                type: Boolean,
                class: Experiment,
                default: Boolean(true),
                owner: "vmux",
                description: "Gate for demo page",
                requires: ["demo.root"],
            ),
            (
                key: "demo.command",
                type: Boolean,
                class: Operational,
                default: Boolean(false),
                owner: "vmux",
                description: "Kill switch for demo command",
                requires: ["demo.root"],
            ),
            (
                key: "demo.tool",
                type: Boolean,
                class: Config,
                default: Boolean(true),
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

    fn cache() -> &'static std::sync::OnceLock<FeatureManifest> {
        static CACHE: std::sync::OnceLock<FeatureManifest> = std::sync::OnceLock::new();
        &CACHE
    }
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
        r#"(flags: [(key: "a.self", type: Boolean, class: Release, default: Boolean(true), requires: ["a.self"])])"#,
        r#"(flags: [(key: "a.bad", type: Boolean, class: Release, default: Boolean(true), requires: ["Invalid.Parent"])])"#,
        r#"(flags: [(key: "a.dup", type: Boolean, class: Release, default: Boolean(true), requires: ["b.parent", "b.parent"])])"#,
        r#"(flags: [
            (key: "cycle.a", type: Boolean, class: Release, default: Boolean(true), requires: ["cycle.b"]),
            (key: "cycle.b", type: Boolean, class: Release, default: Boolean(true), requires: ["cycle.a"]),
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
        crate::RegistryPlugin,
        FeaturePlugin::<GatedFeature>::default(),
        FlagPlugin,
        ManifestFlagGatePlugin,
    ));
    app.finish();
    app.cleanup();
    app.update();

    let registered = app
        .world_mut()
        .query::<(&FlagDefinition, &FlagState)>()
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
        (FlagKind::Release, "Master gate for gated_demo".into(), true)
    );
    assert_eq!(
        registered["demo.page"],
        (FlagKind::Experiment, "Gate for demo page".into(), true)
    );
    assert_eq!(
        registered["demo.command"],
        (
            FlagKind::KillSwitch,
            "Kill switch for demo command".into(),
            false
        )
    );
    assert_eq!(
        registered["demo.tool"],
        (FlagKind::Dev, "Gate for demo tool".into(), true)
    );

    let snapshot = |world: &mut World| {
        let gate = world
            .query::<&ManifestCapabilityGate>()
            .single(world)
            .unwrap()
            .enabled;
        let surfaces = world
            .query::<&FlagGatedSurface>()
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
        key: FlagKey::from("demo.command"),
        value: FlagValue::Bool(true),
    });
    app.update();
    let (_, surfaces) = snapshot(app.world_mut());
    assert!(surfaces[&(GatedSurfaceKind::Command, "demo.run".into())]);

    app.world_mut().write_message(SetLocalFlagOverrideRequest {
        key: FlagKey::from("demo.page"),
        value: FlagValue::Bool(false),
    });
    app.update();
    let (gate, surfaces) = snapshot(app.world_mut());
    assert!(gate);
    assert!(!surfaces[&(GatedSurfaceKind::Page, "vmux://demo/".into())]);
    assert!(surfaces[&(GatedSurfaceKind::Page, "vmux://demo/inherited/".into())]);
    assert!(!surfaces[&(GatedSurfaceKind::Tool, "demo_inspect".into())]);

    app.world_mut().write_message(SetLocalFlagOverrideRequest {
        key: FlagKey::from("demo.root"),
        value: FlagValue::Bool(false),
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
            key: FlagKey::from("demo.root"),
        });
    app.world_mut()
        .write_message(ClearLocalFlagOverrideRequest {
            key: FlagKey::from("demo.page"),
        });
    app.update();
    let (gate, surfaces) = snapshot(app.world_mut());
    assert!(gate);
    assert!(surfaces[&(GatedSurfaceKind::Page, "vmux://demo/".into())]);
    assert!(surfaces[&(GatedSurfaceKind::Tool, "demo_inspect".into())]);
    assert!(surfaces[&(GatedSurfaceKind::Command, "demo.run".into())]);
}
