use std::fs;
use std::path::{Path, PathBuf};

use syn::{Expr, ExprLit, Lit, Meta};

use super::Workspace;

const FORBIDDEN_DIRECT_DEPS: &[(&str, &str)] = &[
    (
        "bevy",
        "depend on minimal Bevy sub-crates (`bevy_app`, `bevy_ecs`, `bevy_window`, etc.) instead of the `bevy` umbrella crate",
    ),
    (
        "moonshine-save",
        "retired persistence crate; use `vmux_store` / `bevy_world_serialization` instead",
    ),
    (
        "sysinfo",
        "retired system probe crate; use minimal OS/platform primitives instead",
    ),
    (
        "chrono",
        "retired date/time crate; use `vmux_time` calendar/clock primitives instead",
    ),
    (
        "rfd",
        "retired dialog crate; use platform-native dialog bindings instead",
    ),
    (
        "tray-icon",
        "retired tray crate; use platform-native tray bindings instead",
    ),
    (
        "muda",
        "retired menu crate; use platform-native menu bindings instead",
    ),
    (
        "heck",
        "retired tiny utility crate; use the inline case helper in `vmux_macro`",
    ),
    (
        "shlex",
        "retired tiny utility crate; use the inline shell word splitter in `vmux_api`",
    ),
    (
        "smallvec",
        "retired tiny utility crate; use `Vec` or a small inline helper instead",
    ),
    ("polling", "retired I/O reactor crate; use `tokio` instead"),
    (
        "async-channel",
        "retired channel crate; use `std::sync::mpsc`, `tokio::sync::mpsc`, or `vmux_ecs::channel` instead",
    ),
    (
        "async-io",
        "retired async runtime crate; use `tokio` / `vmux_ecs::AsyncRuntime` instead",
    ),
    (
        "async-lock",
        "retired async sync crate; use `tokio::sync` instead",
    ),
    (
        "crossbeam-channel",
        "retired channel crate; use `std::sync::mpsc` or `vmux_ecs::channel` instead",
    ),
];

const CENTRALIZED_WORKSPACE_DEPS: &[&str] = &[
    "tracing",
    "sha2",
    "base64",
    "libc",
    "tempfile",
    "flate2",
    "dioxus-ssr",
    "image",
    "semver",
];

#[test]
fn workspace_crates_do_not_depend_on_bevy_umbrella_or_retired_tiny_crates() {
    let root = Workspace::current().0;
    let mut manifests = vec![root.join("Cargo.toml")];
    collect_manifests(&root.join("crates"), &mut manifests);
    manifests.sort();

    let mut violations = Vec::new();
    for manifest_path in manifests {
        let rel = manifest_path
            .strip_prefix(&root)
            .unwrap_or(&manifest_path)
            .to_string_lossy()
            .replace('\\', "/");
        let Ok(manifest_source) = fs::read_to_string(&manifest_path) else {
            continue;
        };
        for hit in audit_forbidden_dependencies(&manifest_source) {
            violations.push(format!("{rel}: {hit}"));
        }
    }

    assert!(
        violations.is_empty(),
        "forbidden umbrella, retired, or ungated wasm-only dependencies found:\n{}",
        violations.join("\n")
    );
}

#[test]
fn workspace_member_crates_inherit_centralized_workspace_dependencies() {
    let root = Workspace::current().0;
    let root_source = fs::read_to_string(root.join("Cargo.toml")).expect("read root Cargo.toml");
    let root_table = toml::from_str::<toml::Table>(&root_source).expect("parse root Cargo.toml");
    let workspace_deps = root_table
        .get("workspace")
        .and_then(toml::Value::as_table)
        .and_then(|ws| ws.get("dependencies"))
        .and_then(toml::Value::as_table)
        .expect("[workspace.dependencies] table");
    let missing_root: Vec<&str> = CENTRALIZED_WORKSPACE_DEPS
        .iter()
        .copied()
        .filter(|dep| !workspace_deps.contains_key(*dep))
        .collect();
    assert!(
        missing_root.is_empty(),
        "root [workspace.dependencies] must define all centralized shared dependencies: {missing_root:?}"
    );

    let excluded: Vec<PathBuf> = root_table
        .get("workspace")
        .and_then(toml::Value::as_table)
        .and_then(|ws| ws.get("exclude"))
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(toml::Value::as_str)
        .map(|entry| root.join(entry))
        .collect();

    let mut manifests = Vec::new();
    collect_manifests(&root.join("crates"), &mut manifests);
    let examples_manifest = root.join("examples/Cargo.toml");
    if examples_manifest.is_file() {
        manifests.push(examples_manifest);
    }
    manifests.retain(|path| !excluded.iter().any(|prefix| path.starts_with(prefix)));
    manifests.sort();

    let mut violations = Vec::new();
    for manifest_path in manifests {
        let rel = manifest_path
            .strip_prefix(&root)
            .unwrap_or(&manifest_path)
            .to_string_lossy()
            .replace('\\', "/");
        let Ok(manifest_source) = fs::read_to_string(&manifest_path) else {
            continue;
        };
        for hit in audit_workspace_dependency_inheritance(&manifest_source) {
            violations.push(format!("{rel}: {hit}"));
        }
    }

    assert!(
        violations.is_empty(),
        "workspace member crates must inherit centralized dependencies via `workspace = true`:\n{}",
        violations.join("\n")
    );
}

#[test]
fn centralized_workspace_dependency_audit_rejects_inline_versions_and_allows_workspace_inheritance()
{
    let manifest = r#"
[package]
name = "demo_member"

[dependencies]
tracing = "0.1"
base64 = { workspace = true, optional = true }
image = { version = "0.25", default-features = false, features = ["png"] }
digest = { package = "sha2", version = "0.10" }
semver.workspace = true

[dev-dependencies]
tempfile = "3"
dioxus-ssr = { workspace = true }
flate2 = { workspace = true }

[target.'cfg(unix)'.dependencies]
libc = "0.2"
"#;

    let violations = audit_workspace_dependency_inheritance(manifest);
    assert_eq!(violations.len(), 5, "{violations:?}");
    assert!(
        violations
            .iter()
            .any(|v| v.contains("[dependencies]") && v.contains("`tracing`"))
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("[dependencies]") && v.contains("`image`"))
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("[dependencies]") && v.contains("`sha2`"))
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("[dev-dependencies]") && v.contains("`tempfile`"))
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("[target.'cfg(unix)'.dependencies]") && v.contains("`libc`"))
    );
}

#[test]
fn dependency_hygiene_audit_rejects_bevy_umbrella_and_retired_tiny_crates_while_allowing_subcrates()
{
    let manifest = r#"
[package]
name = "demo_crate"

[features]
bevy = ["dep:bevy_ecs"]

[workspace.dependencies]
smallvec = "1"
async-io = "2"
crossbeam-channel = "0.5"
web-time = "1.1"
bevy_ecs = "0.20.1"

[dependencies]
bevy = { workspace = true }
bevy_app = { workspace = true }
bevy_ecs = { workspace = true, optional = true }
renamed = { package = "shlex", version = "1" }
chrono = "0.4"
web-time = { workspace = true }

[dev-dependencies]
heck = "0.5"
async-lock = "3"

[target.'cfg(unix)'.dependencies]
bevy_umbrella = { package = "bevy", version = "0.20.1" }
wt = { package = "web-time", version = "1.1" }

[target.'cfg(not(target_arch = "wasm32"))'.dependencies]
web-time = { workspace = true }

[target.'cfg(target_arch = "wasm32")'.dependencies]
web-time = { workspace = true }
"#;

    let violations = audit_forbidden_dependencies(manifest);
    assert_eq!(violations.len(), 12, "{violations:?}");
    assert!(
        violations
            .iter()
            .any(|v| v.contains("[workspace.dependencies]") && v.contains("`smallvec`"))
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("[workspace.dependencies]") && v.contains("`async-io`"))
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("[workspace.dependencies]") && v.contains("`crossbeam-channel`"))
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("[dependencies]") && v.contains("`bevy`"))
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("[dependencies]") && v.contains("`shlex`"))
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("[dependencies]") && v.contains("`chrono`"))
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("[dependencies]") && v.contains("`web-time`"))
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("[dev-dependencies]") && v.contains("`heck`"))
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("[dev-dependencies]") && v.contains("`async-lock`"))
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("[target.'cfg(unix)'.dependencies]") && v.contains("`bevy`"))
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("[target.'cfg(unix)'.dependencies]") && v.contains("`web-time`"))
    );
    assert!(violations.iter().any(|v| {
        v.contains("[target.'cfg(not(target_arch = \"wasm32\"))'.dependencies]")
            && v.contains("`web-time`")
    }));
}

fn audit_forbidden_dependencies(manifest_source: &str) -> Vec<String> {
    let Ok(table) = toml::from_str::<toml::Table>(manifest_source) else {
        return Vec::new();
    };
    let mut violations = Vec::new();
    if let Some(workspace_deps) = table
        .get("workspace")
        .and_then(toml::Value::as_table)
        .and_then(|ws| ws.get("dependencies"))
        .and_then(toml::Value::as_table)
    {
        check_dep_table(
            "[workspace.dependencies]",
            workspace_deps,
            true,
            &mut violations,
        );
    }
    for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
        if let Some(deps) = table.get(section).and_then(toml::Value::as_table) {
            check_dep_table(&format!("[{section}]"), deps, false, &mut violations);
        }
    }
    if let Some(targets) = table.get("target").and_then(toml::Value::as_table) {
        for (target_name, target_value) in targets {
            let Some(target_table) = target_value.as_table() else {
                continue;
            };
            let allow_web_time = is_wasm32_target(target_name);
            for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
                if let Some(deps) = target_table.get(section).and_then(toml::Value::as_table) {
                    check_dep_table(
                        &format!("[target.'{target_name}'.{section}]"),
                        deps,
                        allow_web_time,
                        &mut violations,
                    );
                }
            }
        }
    }
    violations
}

fn check_dep_table(
    section: &str,
    deps: &toml::Table,
    allow_web_time: bool,
    violations: &mut Vec<String>,
) {
    for (key, value) in deps {
        let package_name = value
            .as_table()
            .and_then(|entry| entry.get("package"))
            .and_then(toml::Value::as_str)
            .unwrap_or(key.as_str());
        for &(forbidden, reason) in FORBIDDEN_DIRECT_DEPS {
            if package_name == forbidden {
                violations.push(format!("{section} declares `{forbidden}` ({reason})"));
            }
        }
        if package_name == "web-time" && !allow_web_time {
            violations.push(format!(
                "{section} declares `web-time` outside `[target.'cfg(target_arch = \"wasm32\")'.dependencies]` (gate `web-time` strictly to wasm32 and use `std::time` on native targets)"
            ));
        }
    }
}

fn audit_workspace_dependency_inheritance(manifest_source: &str) -> Vec<String> {
    let Ok(table) = toml::from_str::<toml::Table>(manifest_source) else {
        return Vec::new();
    };
    let mut violations = Vec::new();
    for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
        if let Some(deps) = table.get(section).and_then(toml::Value::as_table) {
            check_workspace_inheritance(&format!("[{section}]"), deps, &mut violations);
        }
    }
    if let Some(targets) = table.get("target").and_then(toml::Value::as_table) {
        for (target_name, target_value) in targets {
            let Some(target_table) = target_value.as_table() else {
                continue;
            };
            for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
                if let Some(deps) = target_table.get(section).and_then(toml::Value::as_table) {
                    check_workspace_inheritance(
                        &format!("[target.'{target_name}'.{section}]"),
                        deps,
                        &mut violations,
                    );
                }
            }
        }
    }
    violations
}

fn check_workspace_inheritance(section: &str, deps: &toml::Table, violations: &mut Vec<String>) {
    for (key, value) in deps {
        let package_name = value
            .as_table()
            .and_then(|entry| entry.get("package"))
            .and_then(toml::Value::as_str)
            .unwrap_or(key.as_str());
        if !CENTRALIZED_WORKSPACE_DEPS.contains(&package_name) {
            continue;
        }
        let inherits_workspace = value
            .as_table()
            .and_then(|entry| entry.get("workspace"))
            .and_then(toml::Value::as_bool)
            == Some(true);
        if !inherits_workspace {
            violations.push(format!(
                "{section} declares `{package_name}` inline instead of inheriting `workspace = true`"
            ));
        }
    }
}

fn is_wasm32_target(target_name: &str) -> bool {
    if target_name.starts_with("wasm32-") {
        return true;
    }
    let Ok(Meta::List(list)) = syn::parse_str::<Meta>(target_name) else {
        return false;
    };
    if !list.path.is_ident("cfg") {
        return false;
    }
    let Ok(Meta::NameValue(nv)) = syn::parse2::<Meta>(list.tokens) else {
        return false;
    };
    nv.path.is_ident("target_arch")
        && matches!(
            &nv.value,
            Expr::Lit(ExprLit {
                lit: Lit::Str(lit),
                ..
            }) if lit.value() == "wasm32"
        )
}

fn collect_manifests(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().and_then(|name| name.to_str()) == Some("target") {
                continue;
            }
            collect_manifests(&path, out);
        } else if path.file_name().and_then(|name| name.to_str()) == Some("Cargo.toml") {
            out.push(path);
        }
    }
}
