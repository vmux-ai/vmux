use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use syn::{File, Item, PathArguments, Type};

use super::{Workspace, cfg_test};

const ALLOWED_APP_WORLD_HOLDERS: &[(&str, &str)] = &[
    (
        "crates/product/app/vmux_tui/src/window_host.rs",
        "TuiWindowHost",
    ),
    (
        "crates/product/feature/vmux_remote/src/client/runtime.rs",
        "MobileRuntime",
    ),
    (
        "crates/sdk/vmux_ecs/src/ui/registry.rs",
        "EventAppRegistrar",
    ),
    ("crates/sdk/vmux_ecs/src/ui_state.rs", "StateAppRegistrar"),
    (
        "crates/sdk/vmux_inspect/src/snapshot/capture.rs",
        "SnapshotEntityCapture",
    ),
    ("crates/sdk/vmux_inspect/src/world.rs", "ArchetypeScanner"),
    ("crates/sdk/vmux_inspect/src/world.rs", "EntityReader"),
    ("crates/sdk/vmux_inspect/src/world.rs", "WorldCatalogReader"),
    (
        "crates/sdk/vmux_inspect/src/world.rs",
        "WorldIntrospectionReader",
    ),
];

#[test]
fn production_structs_do_not_wrap_app_or_world() {
    let root = Workspace::current().0;
    let crates_dir = root.join("crates");
    let mut files = Vec::new();
    collect_production_files(&crates_dir, &root, &mut files);

    let mut test_only_files = BTreeSet::new();
    let mut parsed_files = Vec::new();
    for (rel, path, source) in files {
        let Ok(file) = syn::parse_file(&source) else {
            continue;
        };
        collect_cfg_test_external_modules(&file.items, &path, &root, &mut test_only_files);
        parsed_files.push((rel, file));
    }

    let allowlist: BTreeSet<(String, String)> = ALLOWED_APP_WORLD_HOLDERS
        .iter()
        .map(|(path, name)| ((*path).to_string(), (*name).to_string()))
        .collect();
    let mut found = BTreeSet::new();
    let mut violations = Vec::new();

    for (rel, file) in &parsed_files {
        if test_only_files.contains(rel) {
            continue;
        }
        for (struct_name, field_ty) in audit_app_world_wrappers(file) {
            let key = (rel.clone(), struct_name.clone());
            found.insert(key.clone());
            if !allowlist.contains(&key) {
                violations.push(format!(
                    "{rel}: struct `{struct_name}` holds `{field_ty}` (use Bevy systems, pure-data components, or plain helper functions instead)"
                ));
            }
        }
    }

    let stale: Vec<String> = allowlist
        .difference(&found)
        .map(|(path, name)| format!("{path}::{name}"))
        .collect();

    assert!(
        violations.is_empty(),
        "production structs must not wrap App, BevyApp, or World:\n{}",
        violations.join("\n")
    );
    assert!(
        stale.is_empty(),
        "retire resolved entries from ALLOWED_APP_WORLD_HOLDERS:\n{}",
        stale.join("\n")
    );
}

#[test]
fn app_world_wrapper_audit_rejects_wrappers_and_allows_callbacks_and_tests() {
    let sample = syn::parse_file(
        r#"
        struct CliRunner(App);
        struct MobileRunner(BevyApp);
        struct PostMortemCapture<'a>(&'a mut App);
        struct ReadApp<'a>(&'a App);
        struct EntityReader<'a>(&'a World);
        struct WorldMutHolder<'a> {
            world: &'a mut World,
        }
        struct WorldOwner {
            world: bevy_ecs::world::World,
        }
        struct Callbacks {
            setup: fn(&mut App),
            inspect: Option<fn(&mut World) -> usize>,
            deps: Vec<fn(&mut App)>,
        }
        #[cfg(test)]
        mod tests {
            struct TestFixture(App);
            struct TestWorld<'a>(&'a mut World);
        }
        "#,
    )
    .unwrap();

    let found = audit_app_world_wrappers(&sample);
    assert_eq!(
        found,
        vec![
            ("CliRunner".to_string(), "App".to_string()),
            ("MobileRunner".to_string(), "BevyApp".to_string()),
            ("PostMortemCapture".to_string(), "&mut App".to_string()),
            ("ReadApp".to_string(), "&App".to_string()),
            ("EntityReader".to_string(), "&World".to_string()),
            ("WorldMutHolder".to_string(), "&mut World".to_string()),
            ("WorldOwner".to_string(), "World".to_string()),
        ]
    );
}

fn collect_production_files(dir: &Path, root: &Path, out: &mut Vec<(String, PathBuf, String)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            if path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(is_excluded_dir)
            {
                continue;
            }
            if let Ok(rel) = path.strip_prefix(root) {
                let rel_str = rel.to_string_lossy().replace('\\', "/");
                if rel_str == "crates/sdk/vmux_test" {
                    continue;
                }
            }
            collect_production_files(&path, root, out);
            continue;
        }
        let Ok(rel) = path.strip_prefix(root) else {
            continue;
        };
        if is_production_source_path(rel)
            && let Ok(source) = std::fs::read_to_string(&path)
        {
            out.push((rel.to_string_lossy().replace('\\', "/"), path, source));
        }
    }
}

fn is_excluded_dir(name: &str) -> bool {
    matches!(name, "target" | "tests" | "benches" | "examples" | "lints")
}

fn is_production_source_path(rel: &Path) -> bool {
    let Some(name) = rel.file_name().and_then(|value| value.to_str()) else {
        return false;
    };
    if rel.extension().and_then(|value| value.to_str()) != Some("rs")
        || name == "build.rs"
        || name == "tests.rs"
        || name.ends_with("_test.rs")
        || name.ends_with("_tests.rs")
    {
        return false;
    }
    !rel.components()
        .any(|component| component.as_os_str().to_str().is_some_and(is_excluded_dir))
}

fn collect_cfg_test_external_modules(
    items: &[Item],
    file_path: &Path,
    root: &Path,
    test_only_files: &mut BTreeSet<String>,
) {
    let Some(parent) = file_path.parent() else {
        return;
    };
    let stem = file_path
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("");
    let child_dir = if matches!(stem, "lib" | "main" | "mod") {
        parent.to_path_buf()
    } else {
        parent.join(stem)
    };
    for item in items {
        let Item::Mod(module) = item else {
            continue;
        };
        if module.content.is_some() {
            if !cfg_test(&module.attrs)
                && let Some((_, nested)) = &module.content
            {
                collect_cfg_test_external_modules(nested, file_path, root, test_only_files);
            }
            continue;
        }
        if !cfg_test(&module.attrs) {
            continue;
        }
        let mod_name = module.ident.to_string();
        for candidate in [
            child_dir.join(format!("{mod_name}.rs")),
            parent.join(format!("{mod_name}.rs")),
        ] {
            if let Ok(rel) = candidate.strip_prefix(root) {
                test_only_files.insert(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
}

fn audit_app_world_wrappers(file: &File) -> Vec<(String, String)> {
    let mut found = Vec::new();
    collect_struct_wrappers(&file.items, &mut found);
    found
}

fn collect_struct_wrappers(items: &[Item], found: &mut Vec<(String, String)>) {
    for item in items {
        match item {
            Item::Mod(module) if !cfg_test(&module.attrs) => {
                if let Some((_, nested)) = &module.content {
                    collect_struct_wrappers(nested, found);
                }
            }
            Item::Struct(item_struct) if !cfg_test(&item_struct.attrs) => {
                for field in &item_struct.fields {
                    if let Some(kind) = app_or_world_field(&field.ty) {
                        found.push((item_struct.ident.to_string(), kind));
                        break;
                    }
                }
            }
            _ => {}
        }
    }
}

fn app_or_world_field(ty: &Type) -> Option<String> {
    match ty {
        Type::Group(group) => app_or_world_field(&group.elem),
        Type::Paren(paren) => app_or_world_field(&paren.elem),
        Type::Reference(reference) => {
            let inner = bare_app_or_world_ident(&reference.elem)?;
            let prefix = if reference.mutability.is_some() {
                "&mut "
            } else {
                "&"
            };
            Some(format!("{prefix}{inner}"))
        }
        _ => bare_app_or_world_ident(ty).map(str::to_string),
    }
}

fn bare_app_or_world_ident(ty: &Type) -> Option<&'static str> {
    match ty {
        Type::Group(group) => bare_app_or_world_ident(&group.elem),
        Type::Paren(paren) => bare_app_or_world_ident(&paren.elem),
        Type::Path(path) if path.qself.is_none() => {
            let segment = path.path.segments.last()?;
            if !matches!(segment.arguments, PathArguments::None) {
                return None;
            }
            match segment.ident.to_string().as_str() {
                "App" => Some("App"),
                "BevyApp" => Some("BevyApp"),
                "World" => Some("World"),
                _ => None,
            }
        }
        _ => None,
    }
}
