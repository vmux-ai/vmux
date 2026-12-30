use std::fs;
use std::path::Path;

use super::Workspace;

#[test]
fn product_feature_crates_expose_canonical_capability_features_and_no_legacy_core_features() {
    let root = Workspace::current().0;
    assert!(
        !root.join("crates/product/feature").exists(),
        "crates/product/feature/ is retired (VMX-984); place product plugin crates directly under crates/product/<crate>"
    );
    let product_dir = root.join("crates/product");
    let mut crate_dirs: Vec<_> = fs::read_dir(&product_dir)
        .expect("read crates/product")
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_dir()
                && path.join("Cargo.toml").is_file()
                && !matches!(
                    path.file_name().and_then(|name| name.to_str()),
                    Some("vmux_app" | "vmux_contract")
                )
        })
        .collect();
    crate_dirs.sort();
    assert!(
        !crate_dirs.is_empty(),
        "expected product plugin crates under crates/product"
    );

    let mut violations = Vec::new();
    for dir in crate_dirs {
        let manifest_path = dir.join("Cargo.toml");
        let rel = manifest_path
            .strip_prefix(&root)
            .unwrap_or(&manifest_path)
            .to_string_lossy()
            .replace('\\', "/");
        let content = fs::read_to_string(&manifest_path)
            .unwrap_or_else(|error| panic!("failed to read {rel}: {error}"));
        let has_host_module = dir.join("src/host.rs").is_file() || dir.join("src/host").is_dir();
        violations.extend(audit_feature_crate_manifest(
            &rel,
            &content,
            has_host_module,
        ));
        if !has_feature_manifest(&dir) {
            violations.push(format!(
                "{rel}: product feature crate must declare `src/vmux.ron` (or crate-root `vmux.ron`)"
            ));
        }
    }

    assert!(
        violations.is_empty(),
        "product feature crate layout and Cargo feature violations:\n{}",
        violations.join("\n")
    );
}

#[test]
fn feature_crate_layout_guard_catches_missing_host_uncomposed_app_and_legacy_core() {
    let valid_host = r#"
[package]
name = "vmux_alpha"

[features]
default = ["host"]
host = []
"#;
    assert!(audit_feature_crate_manifest("alpha/Cargo.toml", valid_host, true).is_empty());

    let valid_ui_only = r#"
[package]
name = "vmux_beta"

[features]
default = ["ui"]
ui = []
"#;
    assert!(audit_feature_crate_manifest("beta/Cargo.toml", valid_ui_only, false).is_empty());

    let valid_composed_app = r#"
[package]
name = "vmux_gamma"

[features]
default = ["app"]
ui = []
host = []
app = ["host", "ui"]
"#;
    assert!(audit_feature_crate_manifest("gamma/Cargo.toml", valid_composed_app, true).is_empty());

    let missing_capability = r#"
[package]
name = "vmux_missing"

[features]
default = []
local = []
"#;
    let missing_errors =
        audit_feature_crate_manifest("missing/Cargo.toml", missing_capability, false);
    assert_eq!(missing_errors.len(), 1);
    assert!(missing_errors[0].contains("canonical `host`"));

    let ui_only_with_host_module =
        audit_feature_crate_manifest("ui_with_host/Cargo.toml", valid_ui_only, true);
    assert_eq!(ui_only_with_host_module.len(), 1);
    assert!(ui_only_with_host_module[0].contains("src/host"));

    let uncomposed_app = r#"
[package]
name = "vmux_badapp"

[features]
default = ["app"]
app = ["dep:bevy_ecs"]
legacy-core = []
"#;
    let bad_app_errors = audit_feature_crate_manifest("badapp/Cargo.toml", uncomposed_app, true);
    assert_eq!(bad_app_errors.len(), 3, "errors: {bad_app_errors:?}");
    assert!(bad_app_errors.iter().any(|e| e.contains("legacy-core")));
    assert!(
        bad_app_errors
            .iter()
            .any(|e| e.contains("canonical `host`"))
    );
    assert!(bad_app_errors.iter().any(|e| e.contains("`app`")));
}

fn has_feature_manifest(crate_dir: &Path) -> bool {
    crate_dir.join("src/vmux.ron").is_file() || crate_dir.join("vmux.ron").is_file()
}

fn audit_feature_crate_manifest(rel: &str, content: &str, has_host_module: bool) -> Vec<String> {
    let Ok(table) = toml::from_str::<toml::Table>(content) else {
        return vec![format!("{rel}: invalid Cargo.toml")];
    };
    let Some(features) = table.get("features").and_then(toml::Value::as_table) else {
        return vec![format!(
            "{rel}: missing `[features]` table with canonical `host` (or `ui`) capability feature"
        )];
    };

    let mut violations = Vec::new();
    for key in features.keys() {
        if key.ends_with("-core") {
            violations.push(format!(
                "{rel}: legacy `{key}` Cargo feature is forbidden in product feature crates; keep domain types unconditional and use `host`/`ui`/`app`"
            ));
        }
    }

    let has_host = features.contains_key("host");
    let has_ui = features.contains_key("ui");
    if !has_host && !has_ui {
        violations.push(format!(
            "{rel}: product feature crate must define a canonical `host` (or `ui` if UI-only) Cargo feature"
        ));
    } else if has_host_module && !has_host {
        violations.push(format!(
            "{rel}: product feature crate contains `src/host` and must define a canonical `host` Cargo feature"
        ));
    }

    if let Some(app_entries) = features.get("app").and_then(toml::Value::as_array) {
        let composes_capability = app_entries.iter().any(|entry| {
            entry
                .as_str()
                .is_some_and(|name| name == "host" || name == "ui")
        });
        if !composes_capability {
            violations.push(format!(
                "{rel}: Cargo feature `app` must compose `host` and/or `ui` instead of replacing them"
            ));
        }
    }

    violations
}
