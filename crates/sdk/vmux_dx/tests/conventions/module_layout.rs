use std::fs;
use std::path::Path;

use super::Workspace;

#[test]
fn modules_follow_the_workspace_physical_layout() {
    let crates_dir = Workspace::current().0.join("crates");
    let mut violations = Vec::new();
    audit_module_layout(&crates_dir, &mut violations);

    assert!(
        violations.is_empty(),
        "modules must avoid mod.rs, generic collection names, and one-child directory splits:\n{}",
        violations.join("\n")
    );
}

pub(super) fn audit_module_layout(dir: &Path, violations: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().and_then(|name| name.to_str()) == Some("target") {
                continue;
            }
            let sibling = path.with_extension("rs");
            if sibling.is_file() {
                let children = fs::read_dir(&path)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter(|entry| {
                        entry.path().extension().and_then(|value| value.to_str()) == Some("rs")
                            && entry.path().file_name().and_then(|value| value.to_str())
                                != Some("tests.rs")
                    })
                    .count();
                if children == 1 {
                    violations.push(format!("{}: one-child module directory", path.display()));
                }
            }
            if path.file_name().and_then(|name| name.to_str()) == Some("systems") {
                violations.push(format!("{}: generic systems directory", path.display()));
            }
            audit_driver_dir(&path, violations);
            audit_module_layout(&path, violations);
            continue;
        }
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if name == "mod.rs"
            || matches!(
                name,
                "helper.rs"
                    | "helpers.rs"
                    | "page_state.rs"
                    | "tools.rs"
                    | "util.rs"
                    | "utils.rs"
                    | "view.rs"
            )
        {
            violations.push(path.display().to_string());
        }
        if matches!(name, "page.rs" | "ui_state.rs")
            && path
                .components()
                .any(|component| component.as_os_str() == "feature")
        {
            violations.push(path.display().to_string());
        }
        audit_driver_file(&path, name, violations);
    }
}

fn in_crate_src(path: &Path) -> bool {
    path.components()
        .any(|component| component.as_os_str() == "src")
}

fn audit_driver_dir(path: &Path, violations: &mut Vec<String>) {
    if !in_crate_src(path) {
        return;
    }
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return;
    };
    if name == "drivers"
        || name.ends_with("_driver")
        || name.ends_with("_io")
        || name.ends_with("_native")
    {
        violations.push(format!(
            "{}: non-canonical driver directory; place drivers under src/driver/",
            path.display()
        ));
    }
    if name == "driver"
        && path
            .parent()
            .and_then(|parent| parent.file_name())
            .and_then(|parent| parent.to_str())
            != Some("src")
    {
        violations.push(format!(
            "{}: nested driver directory; place drivers under src/driver/",
            path.display()
        ));
    }
}

fn audit_driver_file(path: &Path, name: &str, violations: &mut Vec<String>) {
    if !in_crate_src(path) {
        return;
    }
    if name.ends_with("_driver.rs") || name.ends_with("_io.rs") || name.ends_with("_native.rs") {
        violations.push(format!(
            "{}: non-canonical driver filename; place drivers in src/driver.rs or src/driver/",
            path.display()
        ));
    }
    if name == "driver.rs"
        && path
            .parent()
            .and_then(|parent| parent.file_name())
            .and_then(|parent| parent.to_str())
            != Some("src")
    {
        violations.push(format!(
            "{}: nested driver module; place drivers at src/driver.rs",
            path.display()
        ));
    }
}
