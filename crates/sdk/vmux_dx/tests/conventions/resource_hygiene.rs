use std::collections::BTreeSet;
use std::path::Path;

use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::{
    Attribute, GenericArgument, Item, ItemStruct, Meta, Path as SynPath, PathArguments, Token, Type,
};

use super::{Workspace, cfg_test, test_source, walk};

const ALLOWLIST: &[(&str, &str)] = &[
    (
        "crates/product/vmux_browser/src/platform/macos/page_discovery.rs",
        "OpenScratch",
    ),
    ("crates/sdk/vmux_flex/src/tree.rs", "FlexTree"),
    ("crates/sdk/vmux_test/src/ui_recorder.rs", "RecordedUiState"),
    ("crates/sdk/vmux_tui_dom/src/render.rs", "TuiNodeIndex"),
];

#[test]
fn resources_do_not_store_entity_keyed_maps_or_sets() {
    let root = Workspace::current().0;
    let crates_dir = root.join("crates");
    let allowlist: BTreeSet<(&str, &str)> = ALLOWLIST.iter().copied().collect();
    let mut matched_allowlist = BTreeSet::new();
    let mut violations = Vec::new();

    walk(&crates_dir, &mut |path, source| {
        if test_source(path) || is_non_production(path) {
            return;
        }
        let rel = path
            .strip_prefix(&root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        audit_items(
            &rel,
            &file.items,
            &allowlist,
            &mut matched_allowlist,
            &mut violations,
        );
    });

    assert!(
        violations.is_empty(),
        "Resource structs must not embed Entity-keyed maps or sets; store per-entity state as Components on owning entities:\n{}",
        violations.join("\n")
    );

    let stale: Vec<String> = allowlist
        .iter()
        .filter(|entry| !matched_allowlist.contains(&(entry.0.to_string(), entry.1.to_string())))
        .map(|(path, name)| format!("{path}: {name}"))
        .collect();
    assert!(
        stale.is_empty(),
        "remove retired entries from resource_hygiene::ALLOWLIST:\n{}",
        stale.join("\n")
    );
}

fn is_non_production(path: &Path) -> bool {
    let text = path.to_string_lossy().replace('\\', "/");
    text.contains("/lints/ui/") || text.ends_with("_test.rs")
}

fn audit_items(
    rel_path: &str,
    items: &[Item],
    allowlist: &BTreeSet<(&str, &str)>,
    matched_allowlist: &mut BTreeSet<(String, String)>,
    violations: &mut Vec<String>,
) {
    for item in items {
        match item {
            Item::Struct(item_struct) if !cfg_test(&item_struct.attrs) => {
                audit_struct(
                    rel_path,
                    item_struct,
                    allowlist,
                    matched_allowlist,
                    violations,
                );
            }
            Item::Mod(module) if !cfg_test(&module.attrs) => {
                if let Some((_, nested)) = &module.content {
                    audit_items(rel_path, nested, allowlist, matched_allowlist, violations);
                }
            }
            _ => {}
        }
    }
}

fn audit_struct(
    rel_path: &str,
    item_struct: &ItemStruct,
    allowlist: &BTreeSet<(&str, &str)>,
    matched_allowlist: &mut BTreeSet<(String, String)>,
    violations: &mut Vec<String>,
) {
    if !derives_resource(&item_struct.attrs) {
        return;
    }
    let name = item_struct.ident.to_string();
    let mut bad_fields = Vec::new();
    for (index, field) in item_struct.fields.iter().enumerate() {
        if cfg_test(&field.attrs) {
            continue;
        }
        if let Some(reason) = find_entity_collection(&field.ty) {
            let field_label = field
                .ident
                .as_ref()
                .map(ToString::to_string)
                .unwrap_or_else(|| format!("tuple.{index}"));
            bad_fields.push(format!("{field_label} ({reason})"));
        }
    }
    if bad_fields.is_empty() {
        return;
    }
    if allowlist.contains(&(rel_path, name.as_str())) {
        matched_allowlist.insert((rel_path.to_string(), name));
        return;
    }
    violations.push(format!(
        "{rel_path}:{}: struct {name} has Entity-keyed collection field(s): {}",
        item_struct.ident.span().start().line,
        bad_fields.join(", ")
    ));
}

fn derives_resource(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        if !attr.path().is_ident("derive") {
            return false;
        }
        let Meta::List(list) = &attr.meta else {
            return false;
        };
        let parser = Punctuated::<SynPath, Token![,]>::parse_terminated;
        let Ok(paths) = parser.parse2(list.tokens.clone()) else {
            return false;
        };
        paths.iter().any(|path| {
            path.segments
                .last()
                .is_some_and(|segment| segment.ident == "Resource")
        })
    })
}

fn find_entity_collection(ty: &Type) -> Option<String> {
    match ty {
        Type::Path(type_path) => {
            let segment = type_path.path.segments.last()?;
            let ident = segment.ident.to_string();
            if matches!(ident.as_str(), "EntityHashMap" | "EntityHashSet") {
                return Some(ident);
            }
            if matches!(
                ident.as_str(),
                "HashMap" | "BTreeMap" | "HashSet" | "BTreeSet"
            ) && let PathArguments::AngleBracketed(args) = &segment.arguments
                && let Some(GenericArgument::Type(key_ty)) = args.args.first()
                && key_contains_entity(key_ty)
            {
                return Some(format!("{ident}<Entity...>"));
            }
            if let PathArguments::AngleBracketed(args) = &segment.arguments {
                for arg in &args.args {
                    if let GenericArgument::Type(inner) = arg
                        && let Some(found) = find_entity_collection(inner)
                    {
                        return Some(found);
                    }
                }
            }
            None
        }
        Type::Tuple(tuple) => tuple.elems.iter().find_map(find_entity_collection),
        Type::Array(array) => find_entity_collection(&array.elem),
        Type::Slice(slice) => find_entity_collection(&slice.elem),
        Type::Reference(reference) => find_entity_collection(&reference.elem),
        Type::Paren(paren) => find_entity_collection(&paren.elem),
        Type::Group(group) => find_entity_collection(&group.elem),
        _ => None,
    }
}

fn key_contains_entity(ty: &Type) -> bool {
    match ty {
        Type::Path(type_path) => type_path
            .path
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "Entity"),
        Type::Tuple(tuple) => tuple.elems.iter().any(key_contains_entity),
        Type::Reference(reference) => key_contains_entity(&reference.elem),
        Type::Paren(paren) => key_contains_entity(&paren.elem),
        Type::Group(group) => key_contains_entity(&group.elem),
        _ => false,
    }
}

#[test]
fn resource_hygiene_rejects_entity_keyed_collections_and_respects_allowlist() {
    let source = r#"
        #[derive(Resource, Default)]
        struct BadMap {
            items: HashMap<Entity, String>,
        }

        #[derive(bevy_ecs::prelude::Resource, Default)]
        struct BadTupleKey {
            pending: std::collections::BTreeMap<(Entity, i32), String>,
        }

        #[derive(Resource, Default)]
        struct BadSet(HashSet<Entity>);

        #[derive(Resource, Default)]
        struct BadEntityMap {
            rows: Option<bevy::ecs::entity::EntityHashMap<u32>>,
        }

        #[derive(Resource, Default)]
        struct AllowedIndex {
            rows: EntityHashSet,
        }

        #[derive(Component, Default)]
        struct ComponentMap {
            items: HashMap<Entity, String>,
        }

        #[derive(Resource, Default)]
        struct StringKeyIndex {
            by_name: HashMap<String, Entity>,
        }

        #[cfg(test)]
        #[derive(Resource, Default)]
        struct TestOnlySet(BTreeSet<Entity>);
    "#;

    let file = syn::parse_file(source).expect("parse fixture");
    let allowlist = BTreeSet::from([("crates/example/src/lib.rs", "AllowedIndex")]);
    let mut matched = BTreeSet::new();
    let mut violations = Vec::new();
    audit_items(
        "crates/example/src/lib.rs",
        &file.items,
        &allowlist,
        &mut matched,
        &mut violations,
    );

    assert_eq!(violations.len(), 4, "unexpected violations: {violations:?}");
    assert!(violations.iter().any(|v| v.contains("struct BadMap")));
    assert!(violations.iter().any(|v| v.contains("struct BadTupleKey")));
    assert!(violations.iter().any(|v| v.contains("struct BadSet")));
    assert!(violations.iter().any(|v| v.contains("struct BadEntityMap")));
    assert!(matched.contains(&(
        "crates/example/src/lib.rs".to_string(),
        "AllowedIndex".to_string()
    )));
}
