use std::collections::BTreeSet;
use std::path::Path;

use syn::{File, Item, PathArguments, Type};

use super::cfg_test;
use super::support::workspace_index;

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
    let (found, violations) = workspace_index().with_parsed_files(|workspace| {
        let root = workspace_index().root();
        let mut test_only_files = BTreeSet::new();
        for (meta, file) in workspace.production_files() {
            if meta.rel_path.starts_with("crates/sdk/vmux_test/") {
                continue;
            }
            collect_cfg_test_external_modules(&file.items, &meta.abs_path, root, &mut test_only_files);
        }

        let allowlist: BTreeSet<(String, String)> = ALLOWED_APP_WORLD_HOLDERS
            .iter()
            .map(|(path, name)| ((*path).to_string(), (*name).to_string()))
            .collect();
        let mut found = BTreeSet::new();
        let mut violations = Vec::new();

        for (meta, file) in workspace.production_files() {
            if meta.rel_path.starts_with("crates/sdk/vmux_test/")
                || test_only_files.contains(&meta.rel_path)
            {
                continue;
            }
            for (struct_name, field_ty) in audit_app_world_wrappers(file) {
                let key = (meta.rel_path.clone(), struct_name.clone());
                found.insert(key.clone());
                if !allowlist.contains(&key) {
                    violations.push(format!(
                        "{}: struct `{struct_name}` holds `{field_ty}` (use Bevy systems, pure-data components, or plain helper functions instead)",
                        meta.rel_path
                    ));
                }
            }
        }
        (found, violations)
    });

    let allowlist: BTreeSet<(String, String)> = ALLOWED_APP_WORLD_HOLDERS
        .iter()
        .map(|(path, name)| ((*path).to_string(), (*name).to_string()))
        .collect();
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
