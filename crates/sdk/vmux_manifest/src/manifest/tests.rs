#[cfg(feature = "ecs")]
use std::collections::BTreeMap;
use std::iter;
use std::panic;
use std::ptr;

use super::*;

const SOURCE: &str = r#"(
    pages: [(
        url: "vmux://example/",
        title: "Example",
        permissions: ["PageReady"],
    )],
    commands: [(id: "open", label: "Open", group: "File")],
    tools: [(
        name: "open_file",
        description: "Open a file",
        input_schema: (type: Object),
    )],
    cli: Some((
        default: Some("app.open"),
        providers: Some({"example": (enabled: true)}),
    )),
    policy: Some((enabled: true)),
    settings: Some((enabled: true)),
    session: (enabled: true),
)"#;

#[cfg(feature = "ecs")]
#[derive(Debug, Deserialize, PartialEq, Eq)]
struct Policy {
    enabled: bool,
}

#[cfg(feature = "ecs")]
#[derive(Debug, Deserialize, PartialEq, Eq)]
struct Provider {
    enabled: bool,
}

struct Feature;
struct OtherFeature;
struct InvalidFeature;

impl Feature {
    const MANIFEST: FeatureDeclaration<Self> = FeatureDeclaration {
        source: SOURCE,
        cache: || {
            static CACHE: OnceLock<FeatureManifest> = OnceLock::new();
            &CACHE
        },
        cli_commands: &[],
        marker: PhantomData,
    };
}

impl OtherFeature {
    const MANIFEST: FeatureDeclaration<Self> = FeatureDeclaration {
        source: SOURCE,
        cache: || {
            static CACHE: OnceLock<FeatureManifest> = OnceLock::new();
            &CACHE
        },
        cli_commands: &[],
        marker: PhantomData,
    };
}

impl InvalidFeature {
    const MANIFEST: FeatureDeclaration<Self> = FeatureDeclaration {
        source: "invalid manifest",
        cache: || {
            static CACHE: OnceLock<FeatureManifest> = OnceLock::new();
            &CACHE
        },
        cli_commands: &[],
        marker: PhantomData,
    };
}

#[test]
fn portable_parser_refuses_invalid_page_registration_metadata() {
    for declaration in [
        r#"(url: "", title: "Invalid")"#,
        r#"(url: "relative/path", title: "Invalid", asset_host: "files")"#,
        r#"(url: "vmux:///missing-host", title: "Invalid")"#,
        r#"(url: "vmux://valid/", title: "Invalid", manifest_url: "relative/path")"#,
        r#"(url: "vmux://valid/", title: "Invalid", asset_host: "bad/host")"#,
        r#"(url: "vmux://valid/", title: "Invalid", icon: "UnknownBuiltinIcon")"#,
        r#"(url: "vmux://valid/", title: "Invalid", placement: Some((group: "")))"#,
        r#"(url: "vmux://valid/", title: "Invalid", placement: Some((group: "files", split: Some((anchor_group: "files", allowed_groups: [], axis: Row)))))"#,
        r#"(url: "vmux://valid/", title: "Invalid", placement: Some((group: "files", split: Some((anchor_group: "files", allowed_groups: ["files", "files"], axis: Row)))))"#,
    ] {
        let source = format!("(pages: [{declaration}])");
        assert!(
            FeatureManifest::try_from(source.as_str()).is_err(),
            "{source}"
        );
    }
    assert!(
        FeatureManifest::try_from(
            r#"(pages: [
            (name: "first", url: "vmux://duplicate/", title: "First"),
            (name: "second", url: "vmux://duplicate/", title: "Second"),
        ])"#,
        )
        .is_err()
    );
    FeatureManifest::try_from(
        r#"(pages: [
            (url: "file://", title: "Files", asset_host: "files", icon: "Code"),
            (url: "vmux://logical/", title: "Logical", manifest_url: "vmux://document/"),
        ])"#,
    )
    .unwrap();
}

#[test]
fn typed_declarations_refuse_incompatible_defaults_and_unsafe_offline_lifetimes() {
    let valid = r#"(key: "remote.live", type: Boolean, class: Release,
        default: true, lifecycle: Temporary, owner: "vmux",
        expiry: Some("2027-01-01T00:00:00Z"), offline: RetainOff)"#;
    FeatureManifest::try_from(format!("(flags: [{valid}])").as_str()).unwrap();
    for invalid in [
        valid.replace("default: true", "default: \"true\""),
        valid.replace("owner: \"vmux\"", "owner: \"\""),
        valid.replace("Some(\"2027-01-01T00:00:00Z\")", "None"),
        valid.replace("00:00:00Z", "00:00:00+01:00"),
        valid.replace("remote.live", "Remote.live"),
        valid
            .replace("type: Boolean", "type: Integer")
            .replace("default: true", "default: 1"),
    ] {
        assert!(FeatureManifest::try_from(format!("(flags: [{invalid}])").as_str()).is_err());
    }
    assert!(FeatureManifest::try_from(format!("(flags: [{valid}, {valid}])").as_str()).is_err());
    assert!(FeatureManifest::try_from("(flagz: [])").is_err());
    FeatureManifest::try_from(
        format!("(flags: [{}])", valid.replace("2027-01-01", "2020-01-01")).as_str(),
    )
    .unwrap();
}

#[test]
fn cached_declarations_keep_owner_identity_and_isolate_invalid_sources() {
    let first = <&FeatureManifest>::from(Feature::MANIFEST);
    assert!(panic::catch_unwind(|| <&FeatureManifest>::from(InvalidFeature::MANIFEST)).is_err());
    let repeated = <&FeatureManifest>::from(Feature::MANIFEST);
    assert!(ptr::eq(first, repeated));
    assert!(!ptr::eq(
        first,
        <&FeatureManifest>::from(OtherFeature::MANIFEST)
    ));
    assert_eq!(first.pages[0].permissions, ["PageReady"]);
}

#[cfg(feature = "ecs")]
#[test]
fn one_feature_entity_owns_all_parsed_sections() {
    let mut app = App::new();
    app.add_plugins((RegistryPlugin, ManifestPlugin::new(Feature::MANIFEST)));
    app.update();

    let manifests = app
        .world_mut()
        .query::<&FeatureManifest>()
        .iter(app.world())
        .collect::<Vec<_>>();
    assert_eq!(manifests.len(), 1);
    assert_eq!(manifests[0].pages[0].url, "vmux://example/");
    assert_eq!(manifests[0].pages[0].permissions, ["PageReady"]);
    assert_eq!(manifests[0].commands[0].id, "open");
    assert_eq!(manifests[0].tools[0].name, "open_file");
    assert_eq!(
        manifests[0].cli.as_ref().unwrap().default.as_deref(),
        Some("app.open")
    );
    let providers = crate::cli::CliProviders::<BTreeMap<String, Provider>>::try_from(
        manifests[0].cli.as_ref().unwrap(),
    )
    .unwrap()
    .0
    .unwrap();
    let policy = ParsedManifestSection::<Policy>::try_from(&manifests[0].policy)
        .unwrap()
        .0;
    let settings = ParsedManifestSection::<Policy>::try_from(&manifests[0].settings)
        .unwrap()
        .0;
    let session = ParsedManifestSection::<Policy>::try_from(&manifests[0].session)
        .unwrap()
        .0;
    assert_eq!(providers["example"], Provider { enabled: true });
    assert_eq!(policy, Some(Policy { enabled: true }));
    assert_eq!(settings, Some(Policy { enabled: true }));
    assert_eq!(session, Some(Policy { enabled: true }));
}

#[cfg(feature = "ecs")]
#[test]
fn identical_sources_for_distinct_features_create_distinct_entities() {
    let mut app = App::new();
    app.add_plugins((
        RegistryPlugin,
        ManifestPlugin::new(Feature::MANIFEST),
        ManifestPlugin::new(OtherFeature::MANIFEST),
    ));
    app.update();

    let manifests = app
        .world_mut()
        .query::<&FeatureManifest>()
        .iter(app.world())
        .count();
    assert_eq!(manifests, 2);
}

#[cfg(feature = "ecs")]
#[test]
fn repeated_feature_registration_reuses_the_source_entity() {
    let mut app = App::new();
    app.add_plugins((
        RegistryPlugin,
        ManifestPlugin::new(Feature::MANIFEST),
        ManifestPlugin::new(Feature::MANIFEST),
    ));

    let manifests = app
        .world_mut()
        .query_filtered::<&FeatureManifest, With<FeatureManifestOwner<Feature>>>()
        .iter(app.world())
        .count();
    assert_eq!(manifests, 1);
}

#[test]
fn declaration_conversion_orders_bookmarks_and_excludes_unlisted_pages() {
    let manifest = FeatureManifest::try_from(
        r#"(pages: [
            (url: "git://", title: "Git", icon: "GitBranch", bookmark: Some(20)),
            (url: "vmux://start/", title: "Start", title_message_id: "start-title", icon: "Sparkles", bookmark: Some(10)),
            (url: "vmux://hidden/", title: "Hidden", icon: "Code"),
        ])"#,
    )
    .unwrap();
    let options = iter::once(&manifest).collect::<AddressOptions>().0;
    assert_eq!(
        options
            .iter()
            .map(|option| option.label.as_str())
            .collect::<Vec<_>>(),
        ["Start", "Git"]
    );
    assert_eq!(options[0].label_key, "start-title");
    assert_eq!(options[1].icon, Some(vmux_api::BuiltinIcon::GitBranch));
}

#[test]
fn tool_manifest_parses_disclosure_defaults_and_group_fallbacks() {
    let manifest = FeatureManifest::try_from(
        r#"(
            tools: [
                (
                    name: "simulator_tap",
                    description: "Tap simulator",
                    input_schema: (type: Object),
                ),
                (
                    name: "notify",
                    description: "Notify user",
                    input_schema: (type: Object),
                    disclosure: eager,
                    group: Some("command"),
                ),
                (
                    name: "request_user_choice",
                    description: "Ask user",
                    input_schema: (type: Object),
                    disclosure: Eager,
                    group: Some("session"),
                ),
                (
                    name: "read_layout",
                    description: "Read layout",
                    input_schema: (type: Object),
                    disclosure: Lazy,
                    group: Some("layout"),
                ),
            ],
        )"#,
    )
    .unwrap();

    assert_eq!(manifest.tools[0].disclosure, ToolDisclosure::Lazy);
    assert_eq!(manifest.tools[0].group, None);
    assert_eq!(String::from(&manifest.tools[0]), "simulator");

    assert_eq!(manifest.tools[1].disclosure, ToolDisclosure::Eager);
    assert_eq!(manifest.tools[1].group.as_deref(), Some("command"));
    assert_eq!(String::from(&manifest.tools[1]), "command");

    assert_eq!(manifest.tools[2].disclosure, ToolDisclosure::Eager);
    assert_eq!(String::from(&manifest.tools[2]), "session");

    assert_eq!(manifest.tools[3].disclosure, ToolDisclosure::Lazy);
    assert_eq!(String::from(&manifest.tools[3]), "layout");

    assert!(
        FeatureManifest::try_from(
            r#"(
                tools: [(
                    name: "bad_tool",
                    description: "Bad group",
                    input_schema: (type: Object),
                    group: Some("   "),
                )],
            )"#,
        )
        .is_err()
    );
}

#[test]
fn demo_manifest_declarations_parse_and_reject_unrealistic_prompts() {
    let manifest = FeatureManifest::try_from(
        r#"(demos: [(slug: "containers", category: Developers, tags: ["docker", "vm"], title: "Run local containers", lead: "Boot Linux VM and inspect Compose logs.", prompt: "Start Postgres and Redis Compose stack.", chapters: [(title: "Boot VM", detail: "Start Apple Silicon Linux VM.")])])"#,
    )
    .unwrap();
    assert_eq!(manifest.demos.len(), 1);
    assert_eq!(manifest.demos[0].slug, "containers");
    assert_eq!(manifest.demos[0].category, DemoCategory::Developers);
    assert!(
        FeatureManifest::try_from(
            r#"(demos: [(slug: "bad-self-ref", category: Developers, title: "Bad demo", lead: "Self-referential opener", prompt: "Open https://vmux.ai/ and summarize it.", chapters: [(title: "Open", detail: "Open")])])"#,
        )
        .is_err()
    );
}

#[test]
fn pane_context_match_routes_through_vmux_route_and_external_schemes() {
    for (context, url, expected) in [
        (PaneContext::Any, "https://example.com", true),
        (PaneContext::Any, "   ", false),
        (PaneContext::Web, "https://example.com/a", true),
        (PaneContext::Web, "http://127.0.0.1:8080", true),
        (PaneContext::Web, "vmux://terminal/1", false),
        (PaneContext::Editor, "file:///tmp/main.rs", true),
        (PaneContext::Editor, "vmux://editor/src/lib.rs", true),
        (PaneContext::Editor, "vmux://editor2/src/lib.rs", false),
        (PaneContext::Git, "GIT:///repo", true),
        (PaneContext::Git, "VMUX://GIT/repo", true),
        (PaneContext::Terminal, "vmux://terminal/1", true),
        (PaneContext::Knowledge, "vmux://knowledge/notes/a.md", true),
        (PaneContext::Containers, "vmux://vm/docker/containers", true),
        (PaneContext::Containers, "vmux://docker/images", true),
        (PaneContext::Containers, "vmux://containers/", true),
        (PaneContext::Sessions, "vmux://sessions/abc", true),
        (PaneContext::Simulator, "vmux://simulator/ios", true),
        (PaneContext::Terminal, "vmux://terminal:42/", false),
        (PaneContext::Terminal, "https://terminal/", false),
    ] {
        assert_eq!(
            PaneContextMatch::from((context, url)).0,
            expected,
            "{context:?} for {url:?}"
        );
    }
}
