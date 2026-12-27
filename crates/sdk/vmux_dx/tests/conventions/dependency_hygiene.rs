use std::fs;
use std::path::{Path, PathBuf};

use super::Workspace;

const FORBIDDEN_DIRECT_DEPS: &[(&str, &str)] = &[
    (
        "bevy",
        "depend on minimal Bevy sub-crates (`bevy_app`, `bevy_ecs`, `bevy_window`, etc.) instead of the `bevy` umbrella crate",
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
        "forbidden umbrella or retired tiny dependencies found:\n{}",
        violations.join("\n")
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
bevy_ecs = "0.20.1"

[dependencies]
bevy = { workspace = true }
bevy_app = { workspace = true }
bevy_ecs = { workspace = true, optional = true }
renamed = { package = "shlex", version = "1" }

[dev-dependencies]
heck = "0.5"

[target.'cfg(unix)'.dependencies]
bevy_umbrella = { package = "bevy", version = "0.20.1" }
"#;

    let violations = audit_forbidden_dependencies(manifest);
    assert_eq!(violations.len(), 5, "{violations:?}");
    assert!(
        violations
            .iter()
            .any(|v| v.contains("[workspace.dependencies]") && v.contains("`smallvec`"))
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
            .any(|v| v.contains("[dev-dependencies]") && v.contains("`heck`"))
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("[target.'cfg(unix)'.dependencies]") && v.contains("`bevy`"))
    );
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
        check_dep_table("[workspace.dependencies]", workspace_deps, &mut violations);
    }
    for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
        if let Some(deps) = table.get(section).and_then(toml::Value::as_table) {
            check_dep_table(&format!("[{section}]"), deps, &mut violations);
        }
    }
    if let Some(targets) = table.get("target").and_then(toml::Value::as_table) {
        for (target_name, target_value) in targets {
            let Some(target_table) = target_value.as_table() else {
                continue;
            };
            for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
                if let Some(deps) = target_table.get(section).and_then(toml::Value::as_table) {
                    check_dep_table(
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

fn check_dep_table(section: &str, deps: &toml::Table, violations: &mut Vec<String>) {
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
    }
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
