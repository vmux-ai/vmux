use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::path::Path;

use bevy_app::App;
use bevy_ecs::hierarchy::ChildOf;
use bevy_ecs::query::With;
use syn::visit::{self, Visit};
use syn::{ExprMethodCall, Item, Type};
use vmux_ecs::cli::{CliInvocation, CliOutcome};
use vmux_feature::manifest::FeatureManifest;

use super::{
    GeneratedFiles, ScaffoldError, ScaffoldFailure, ScaffoldJsonReport, ScaffoldPlugin,
    ScaffoldReportOutput, ScaffoldTarget, TargetDir, TargetKind, TargetName,
};

struct ScaffoldOutcome {
    result: Result<u8, String>,
    failure: Option<ScaffoldError>,
    output: Option<String>,
    target: Option<(TargetKind, String, Vec<String>)>,
}

fn run_scaffold(command: &str, arguments: BTreeMap<String, Vec<OsString>>) -> ScaffoldOutcome {
    let mut app = App::new();
    app.add_plugins(ScaffoldPlugin);
    let entity = app
        .world_mut()
        .spawn(CliInvocation {
            command: command.into(),
            arguments,
        })
        .id();
    app.update();

    let result = app
        .world()
        .get::<CliOutcome>(entity)
        .expect("CliOutcome must be populated")
        .0
        .clone();
    let failure = app
        .world()
        .get::<ScaffoldFailure>(entity)
        .map(|item| item.0.clone());
    let output = app
        .world()
        .get::<ScaffoldReportOutput>(entity)
        .map(|item| item.0.clone());
    let mut target_query = app.world_mut().query_filtered::<(
        &ChildOf,
        &TargetKind,
        &TargetName,
        &TargetDir,
        &GeneratedFiles,
    ), With<ScaffoldTarget>>();
    let target = target_query
        .iter(app.world())
        .find(|(parent, _, _, _, _)| parent.parent() == entity)
        .map(|(_, kind, name, _, files)| {
            let paths = files
                .0
                .iter()
                .map(|file| file.relative.to_string_lossy().replace('\\', "/"))
                .collect();
            (*kind, name.0.clone(), paths)
        });
    ScaffoldOutcome {
        result,
        failure,
        output,
        target,
    }
}

#[derive(Default)]
struct UnwrapVisitor {
    count: usize,
}

impl<'ast> Visit<'ast> for UnwrapVisitor {
    fn visit_expr_method_call(&mut self, call: &'ast ExprMethodCall) {
        if call.method == "unwrap" && call.args.is_empty() {
            self.count += 1;
        }
        visit::visit_expr_method_call(self, call);
    }
}

fn contains_rust_comment(source: &str) -> bool {
    let bytes = source.as_bytes();
    let mut index = 0;
    let mut in_string = false;
    while index < bytes.len() {
        if in_string {
            if bytes[index] == b'\\' {
                index += 2;
                continue;
            }
            if bytes[index] == b'"' {
                in_string = false;
            }
            index += 1;
            continue;
        }
        if bytes[index] == b'"' {
            in_string = true;
            index += 1;
            continue;
        }
        if index + 1 < bytes.len()
            && bytes[index] == b'/'
            && (bytes[index + 1] == b'/' || bytes[index + 1] == b'*')
        {
            return true;
        }
        index += 1;
    }
    false
}

fn assert_clean_rust_source(path: &Path, source: &str, forbid_unwrap: bool) {
    assert!(
        !contains_rust_comment(source),
        "{} must contain zero Rust comments",
        path.display()
    );
    assert!(
        !source.contains("#[allow(") && !source.contains("#![allow("),
        "{} must contain zero #[allow(...)] attributes",
        path.display()
    );
    let parsed = syn::parse_file(source)
        .unwrap_or_else(|error| panic!("{} must parse as valid Rust: {error}", path.display()));

    let mut ecs_types = BTreeSet::new();
    for item in &parsed.items {
        if let Item::Type(alias) = item {
            let rendered = quote::quote!(#alias).to_string();
            assert!(
                !rendered.contains("Query <") && !rendered.contains("Query<"),
                "{} must use inline Query<...> without Query type aliases",
                path.display()
            );
        }
        let attrs = match item {
            Item::Struct(item) => Some((item.ident.to_string(), &item.attrs)),
            Item::Enum(item) => Some((item.ident.to_string(), &item.attrs)),
            _ => None,
        };
        if let Some((ident, attrs)) = attrs {
            let derives_ecs = attrs.iter().any(|attr| {
                let text = quote::quote!(#attr).to_string();
                text.contains("Component")
                    || text.contains("Resource")
                    || text.contains("Message")
                    || text.contains("Event")
                    || text.contains("EntityEvent")
            });
            if derives_ecs {
                ecs_types.insert(ident);
            }
        }
    }

    for item in &parsed.items {
        if let Item::Impl(item_impl) = item
            && item_impl.trait_.is_none()
            && let Type::Path(type_path) = item_impl.self_ty.as_ref()
            && let Some(segment) = type_path.path.segments.last()
        {
            let name = segment.ident.to_string();
            assert!(
                !ecs_types.contains(&name),
                "{} must have zero inherent impl blocks on ECS type `{name}`",
                path.display()
            );
        }
    }

    if forbid_unwrap {
        let mut visitor = UnwrapVisitor::default();
        visitor.visit_file(&parsed);
        assert_eq!(
            visitor.count,
            0,
            "{} must contain zero .unwrap() calls",
            path.display()
        );
    }
}

#[test]
fn new_app_crate_and_plugin_pass_policy_and_conventions() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    let app_outcome = run_scaffold(
        "dx.new.app",
        BTreeMap::from([
            ("name".into(), vec!["orbit-deck".into()]),
            ("dir".into(), vec![root.as_os_str().to_os_string()]),
            ("json".into(), vec!["true".into()]),
        ]),
    );
    assert_eq!(app_outcome.result, Ok(0));
    let app_report: ScaffoldJsonReport =
        serde_json::from_str(&app_outcome.output.unwrap()).unwrap();
    assert_eq!(app_report.kind, TargetKind::App);
    assert_eq!(app_report.name, "orbit-deck");
    assert_eq!(
        app_report.files,
        vec![
            "Cargo.toml",
            "src/main.rs",
            "README.md",
            ".gitignore",
            "src/vmux.ron",
            "tests/smoke.rs"
        ]
    );
    assert_eq!(app_report.workspace_member, None);
    assert_eq!(
        app_outcome.target,
        Some((
            TargetKind::App,
            "orbit-deck".into(),
            vec![
                "Cargo.toml".into(),
                "src/main.rs".into(),
                "README.md".into(),
                ".gitignore".into(),
                "src/vmux.ron".into(),
                "tests/smoke.rs".into(),
            ],
        ))
    );

    let app_dir = root.join("orbit-deck");
    let app_cargo = fs::read_to_string(app_dir.join("Cargo.toml")).unwrap();
    let app_toml: toml::Value = toml::from_str(&app_cargo).unwrap();
    assert_eq!(app_toml["package"]["name"].as_str(), Some("orbit-deck"));
    assert_eq!(
        app_toml["package"]["license"].as_str(),
        Some("MIT OR Apache-2.0")
    );
    let app_main = fs::read_to_string(app_dir.join("src/main.rs")).unwrap();
    assert!(app_main.contains("pub struct OrbitDeckPlugin;"));
    assert!(app_main.contains("DesktopPlugin::titled(\"orbit-deck\")"));
    assert_clean_rust_source(&app_dir.join("src/main.rs"), &app_main, true);
    let app_readme = fs::read_to_string(app_dir.join("README.md")).unwrap();
    assert!(app_readme.contains("# orbit-deck"));
    assert!(app_dir.join(".gitignore").is_file());
    let app_smoke = fs::read_to_string(app_dir.join("tests/smoke.rs")).unwrap();
    assert_clean_rust_source(&app_dir.join("tests/smoke.rs"), &app_smoke, true);
    let app_ron = fs::read_to_string(app_dir.join("src/vmux.ron")).unwrap();
    let app_manifest = FeatureManifest::try_parse(&app_ron).unwrap();
    assert_eq!(app_manifest.flags.len(), 1);
    assert_eq!(app_manifest.flags[0].key, "orbit_deck.enabled");

    let headless_outcome = run_scaffold(
        "dx.new.app",
        BTreeMap::from([
            ("name".into(), vec!["orbit_headless".into()]),
            ("headless".into(), vec!["true".into()]),
            ("dir".into(), vec![root.as_os_str().to_os_string()]),
        ]),
    );
    assert_eq!(headless_outcome.result, Ok(0));
    let headless_main = fs::read_to_string(root.join("orbit_headless/src/main.rs")).unwrap();
    assert!(headless_main.contains("pub struct OrbitHeadlessPlugin;"));
    assert!(headless_main.contains("Query<(Entity, &mut OrbitHeadlessItem)>"));
    assert_clean_rust_source(
        &root.join("orbit_headless/src/main.rs"),
        &headless_main,
        true,
    );

    let conflict_profile = run_scaffold(
        "dx.new.app",
        BTreeMap::from([
            ("name".into(), vec!["bad_combo".into()]),
            ("web".into(), vec!["true".into()]),
            ("tui".into(), vec!["true".into()]),
            ("dir".into(), vec![root.as_os_str().to_os_string()]),
        ]),
    );
    assert!(conflict_profile.result.is_err());
    assert_eq!(
        conflict_profile.failure,
        Some(ScaffoldError::ConflictingAppProfile)
    );

    let force_overwrite = run_scaffold(
        "dx.new.app",
        BTreeMap::from([
            ("name".into(), vec!["orbit-deck".into()]),
            ("tui".into(), vec!["true".into()]),
            ("force".into(), vec!["true".into()]),
            ("dir".into(), vec![root.as_os_str().to_os_string()]),
        ]),
    );
    assert_eq!(force_overwrite.result, Ok(0));
    let overwritten_main = fs::read_to_string(app_dir.join("src/main.rs")).unwrap();
    assert!(overwritten_main.contains("TUI ready"));

    let root_cargo = root.join("Cargo.toml");
    fs::write(&root_cargo, "[workspace]\nmembers = []\n").unwrap();

    let sdk_outcome = run_scaffold(
        "dx.new.crate",
        BTreeMap::from([
            ("name".into(), vec!["vmux_metric".into()]),
            ("sdk".into(), vec!["true".into()]),
            ("dir".into(), vec![root.as_os_str().to_os_string()]),
            ("json".into(), vec!["true".into()]),
        ]),
    );
    assert_eq!(sdk_outcome.result, Ok(0));
    let sdk_report: ScaffoldJsonReport =
        serde_json::from_str(&sdk_outcome.output.unwrap()).unwrap();
    assert_eq!(sdk_report.kind, TargetKind::SdkCrate);
    assert_eq!(
        sdk_report.workspace_member.as_deref(),
        Some("crates/sdk/vmux_metric")
    );
    assert_eq!(
        sdk_report.files,
        vec!["Cargo.toml", "src/lib.rs", "src/vmux.ron", "src/tests.rs"]
    );
    assert_eq!(
        fs::read_to_string(&root_cargo).unwrap(),
        "[workspace]\nmembers = []\n"
    );

    let sdk_dir = root.join("crates/sdk/vmux_metric");
    let sdk_cargo = fs::read_to_string(sdk_dir.join("Cargo.toml")).unwrap();
    let sdk_toml: toml::Value = toml::from_str(&sdk_cargo).unwrap();
    assert_eq!(
        sdk_toml["package"]["license"].as_str(),
        Some("MIT OR Apache-2.0")
    );
    let sdk_lib = fs::read_to_string(sdk_dir.join("src/lib.rs")).unwrap();
    assert!(sdk_lib.contains("pub struct MetricPlugin;"));
    assert_clean_rust_source(&sdk_dir.join("src/lib.rs"), &sdk_lib, true);
    let sdk_tests = fs::read_to_string(sdk_dir.join("src/tests.rs")).unwrap();
    assert_clean_rust_source(&sdk_dir.join("src/tests.rs"), &sdk_tests, true);
    let sdk_ron = fs::read_to_string(sdk_dir.join("src/vmux.ron")).unwrap();
    let sdk_manifest = FeatureManifest::try_parse(&sdk_ron).unwrap();
    assert_eq!(sdk_manifest.flags[0].key, "metric.enabled");

    let feature_outcome = run_scaffold(
        "dx.new.crate",
        BTreeMap::from([
            ("name".into(), vec!["vmux_notes".into()]),
            ("feature".into(), vec!["true".into()]),
            ("dir".into(), vec![root.as_os_str().to_os_string()]),
        ]),
    );
    assert_eq!(feature_outcome.result, Ok(0));
    let feature_human = feature_outcome.output.unwrap();
    assert!(feature_human.contains("\"crates/product/feature/vmux_notes\","));
    let feature_dir = root.join("crates/product/feature/vmux_notes");
    let feature_cargo = fs::read_to_string(feature_dir.join("Cargo.toml")).unwrap();
    let feature_toml: toml::Value = toml::from_str(&feature_cargo).unwrap();
    assert_eq!(
        feature_toml["package"]["license"].as_str(),
        Some("GPL-3.0-or-later")
    );
    let feature_table = feature_toml["features"].as_table().unwrap();
    assert_eq!(
        feature_table.get("default"),
        Some(&toml::Value::Array(vec![toml::Value::String(
            "host".into()
        )]))
    );
    assert!(feature_table.contains_key("host"));
    assert!(
        feature_table
            .keys()
            .all(|feature_name| !feature_name.ends_with("-core"))
    );
    let feature_lib = fs::read_to_string(feature_dir.join("src/lib.rs")).unwrap();
    assert!(feature_lib.contains("pub struct NotesPlugin;"));
    assert_clean_rust_source(&feature_dir.join("src/lib.rs"), &feature_lib, true);
    let feature_tests = fs::read_to_string(feature_dir.join("src/tests.rs")).unwrap();
    assert_clean_rust_source(&feature_dir.join("src/tests.rs"), &feature_tests, true);
    let feature_ron = fs::read_to_string(feature_dir.join("src/vmux.ron")).unwrap();
    let feature_manifest = FeatureManifest::try_parse(&feature_ron).unwrap();
    assert_eq!(feature_manifest.flags[0].key, "notes.enabled");

    let plugin_outcome = run_scaffold(
        "dx.new.plugin",
        BTreeMap::from([
            ("name".into(), vec!["sync_queue".into()]),
            ("dir".into(), vec![sdk_dir.as_os_str().to_os_string()]),
            ("json".into(), vec!["true".into()]),
        ]),
    );
    assert_eq!(plugin_outcome.result, Ok(0));
    let plugin_report: ScaffoldJsonReport =
        serde_json::from_str(&plugin_outcome.output.unwrap()).unwrap();
    assert_eq!(plugin_report.kind, TargetKind::Plugin);
    assert_eq!(
        plugin_report.files,
        vec!["sync_queue.rs", "sync_queue/tests.rs"]
    );
    assert!(!sdk_dir.join("src/sync_queue/mod.rs").exists());
    let plugin_rs = fs::read_to_string(sdk_dir.join("src/sync_queue.rs")).unwrap();
    assert!(plugin_rs.contains("pub struct SyncQueuePlugin;"));
    assert_clean_rust_source(&sdk_dir.join("src/sync_queue.rs"), &plugin_rs, true);
    let plugin_tests = fs::read_to_string(sdk_dir.join("src/sync_queue/tests.rs")).unwrap();
    assert_clean_rust_source(
        &sdk_dir.join("src/sync_queue/tests.rs"),
        &plugin_tests,
        true,
    );

    let three_word = run_scaffold(
        "dx.new.crate",
        BTreeMap::from([
            ("name".into(), vec!["vmux_foo_bar".into()]),
            ("sdk".into(), vec!["true".into()]),
            ("dir".into(), vec![root.as_os_str().to_os_string()]),
        ]),
    );
    assert!(three_word.result.is_err());
    assert_eq!(
        three_word.failure,
        Some(ScaffoldError::InvalidCrateName("vmux_foo_bar".into()))
    );

    let missing_prefix = run_scaffold(
        "dx.new.crate",
        BTreeMap::from([
            ("name".into(), vec!["widget".into()]),
            ("feature".into(), vec!["true".into()]),
            ("dir".into(), vec![root.as_os_str().to_os_string()]),
        ]),
    );
    assert!(missing_prefix.result.is_err());
    assert_eq!(
        missing_prefix.failure,
        Some(ScaffoldError::InvalidCrateName("widget".into()))
    );

    let bad_app = run_scaffold(
        "dx.new.app",
        BTreeMap::from([
            ("name".into(), vec!["BadApp".into()]),
            ("dir".into(), vec![root.as_os_str().to_os_string()]),
        ]),
    );
    assert!(bad_app.result.is_err());
    assert_eq!(
        bad_app.failure,
        Some(ScaffoldError::InvalidAppName("BadApp".into()))
    );

    let bad_plugin = run_scaffold(
        "dx.new.plugin",
        BTreeMap::from([
            ("name".into(), vec!["bad-plugin".into()]),
            ("dir".into(), vec![sdk_dir.as_os_str().to_os_string()]),
        ]),
    );
    assert!(bad_plugin.result.is_err());
    assert_eq!(
        bad_plugin.failure,
        Some(ScaffoldError::InvalidPluginName("bad-plugin".into()))
    );

    let missing_flag = run_scaffold(
        "dx.new.crate",
        BTreeMap::from([
            ("name".into(), vec!["vmux_alpha".into()]),
            ("dir".into(), vec![root.as_os_str().to_os_string()]),
        ]),
    );
    assert!(missing_flag.result.is_err());
    assert_eq!(missing_flag.failure, Some(ScaffoldError::MissingCrateKind));

    let both_flags = run_scaffold(
        "dx.new.crate",
        BTreeMap::from([
            ("name".into(), vec!["vmux_alpha".into()]),
            ("sdk".into(), vec!["true".into()]),
            ("feature".into(), vec!["true".into()]),
            ("dir".into(), vec![root.as_os_str().to_os_string()]),
        ]),
    );
    assert!(both_flags.result.is_err());
    assert_eq!(
        both_flags.failure,
        Some(ScaffoldError::ConflictingCrateKind)
    );

    let duplicate_app = run_scaffold(
        "dx.new.app",
        BTreeMap::from([
            ("name".into(), vec!["orbit-deck".into()]),
            ("dir".into(), vec![root.as_os_str().to_os_string()]),
        ]),
    );
    assert!(duplicate_app.result.is_err());
    assert_eq!(
        duplicate_app.failure,
        Some(ScaffoldError::TargetAlreadyExists(app_dir))
    );

    let duplicate_plugin = run_scaffold(
        "dx.new.plugin",
        BTreeMap::from([
            ("name".into(), vec!["sync_queue".into()]),
            (
                "dir".into(),
                vec![sdk_dir.join("src").as_os_str().to_os_string()],
            ),
        ]),
    );
    assert!(duplicate_plugin.result.is_err());
    assert_eq!(
        duplicate_plugin.failure,
        Some(ScaffoldError::TargetAlreadyExists(
            sdk_dir.join("src/sync_queue.rs")
        ))
    );
}
