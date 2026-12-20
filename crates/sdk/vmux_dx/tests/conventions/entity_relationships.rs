use std::collections::BTreeSet;
use std::path::Path;

use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::{
    Attribute, GenericArgument, Item, ItemStruct, Meta, Path as SynPath, PathArguments, Token, Type,
};

use super::{Workspace, cfg_test, test_source, walk};

const FOREIGN_KEY_FIELDS: &[&str] = &[
    "session_id",
    "space_id",
    "window_id",
    "pane_id",
    "tab_id",
    "profile_id",
    "account_id",
];

const FOREIGN_KEY_TYPE_NAMES: &[&str] = &[
    "String",
    "str",
    "Uuid",
    "SessionId",
    "SpaceId",
    "WindowId",
    "PaneId",
    "TabId",
    "ProfileId",
    "AccountId",
];

const FROZEN_BASELINE: &[(&str, &str, &str)] = &[
    (
        "crates/product/feature/vmux_account/src/relay.rs",
        "RelayAssertion",
        "account_id",
    ),
    (
        "crates/product/feature/vmux_acp/src/host/handoff.rs",
        "LoadHandoff",
        "session_id",
    ),
    (
        "crates/product/feature/vmux_layout/src/host/archive/topology/metadata.rs",
        "Origin",
        "space_id",
    ),
    (
        "crates/product/feature/vmux_remote/src/client/session.rs",
        "SelectedSession",
        "session_id",
    ),
    (
        "crates/product/feature/vmux_remote/src/client/stream.rs",
        "StreamSession",
        "session_id",
    ),
    (
        "crates/product/feature/vmux_session/src/host/conversation.rs",
        "ConversationTranscript",
        "session_id",
    ),
    (
        "crates/product/feature/vmux_session/src/host/conversation.rs",
        "Log",
        "session_id",
    ),
    (
        "crates/product/feature/vmux_session/src/host/workflow.rs",
        "WorkflowRun",
        "session_id",
    ),
    (
        "crates/product/feature/vmux_space/src/host/project/discovery.rs",
        "PendingRepoRoot",
        "space_id",
    ),
    (
        "crates/product/feature/vmux_team/src/cloud.rs",
        "PendingSync",
        "profile_id",
    ),
];

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct ForeignKeySite {
    rel_path: String,
    struct_name: String,
    field_name: String,
}

#[test]
fn feature_components_do_not_add_string_or_uuid_foreign_keys() {
    let root = Workspace::current().0;
    let current = collect_feature_foreign_key_sites(&root);
    let baseline = frozen_baseline_sites();
    let violations = evaluate_foreign_key_ratchet(&current, &baseline);

    assert!(
        violations.is_empty(),
        "Component structs under crates/product/feature/ must not add string/UUID foreign-key fields (session_id, space_id, window_id, pane_id, tab_id, profile_id, account_id); use Entity or #[relationship] components instead (wire/persistence DTOs deriving Serialize or Deserialize are exempt):\n{}",
        violations
            .iter()
            .map(|site| format!(
                "{}: struct {}::{}",
                site.rel_path, site.struct_name, site.field_name
            ))
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[test]
fn entity_relationships_rejects_new_component_foreign_key_field() {
    let source = r#"
        #[derive(Component)]
        struct Foo {
            space_id: String,
        }

        #[derive(bevy_ecs::prelude::Component)]
        struct Bar {
            account_id: Option<uuid::Uuid>,
            session_id: vmux_api::session::SessionId,
        }
    "#;

    let file = syn::parse_file(source).expect("parse fixture");
    let mut sites = BTreeSet::new();
    collect_file_sites(
        "crates/product/feature/example/src/lib.rs",
        &file.items,
        &mut sites,
    );

    let violations = evaluate_foreign_key_ratchet(&sites, &BTreeSet::new());
    assert_eq!(violations.len(), 3, "unexpected violations: {violations:?}");
    assert!(violations.contains(&ForeignKeySite {
        rel_path: "crates/product/feature/example/src/lib.rs".to_string(),
        struct_name: "Foo".to_string(),
        field_name: "space_id".to_string(),
    }));
    assert!(violations.contains(&ForeignKeySite {
        rel_path: "crates/product/feature/example/src/lib.rs".to_string(),
        struct_name: "Bar".to_string(),
        field_name: "account_id".to_string(),
    }));
    assert!(violations.contains(&ForeignKeySite {
        rel_path: "crates/product/feature/example/src/lib.rs".to_string(),
        struct_name: "Bar".to_string(),
        field_name: "session_id".to_string(),
    }));
}

#[test]
fn entity_relationships_accepts_bevy_relationship_and_entity_components() {
    let source = r#"
        #[derive(Component)]
        #[relationship(relationship_target = SpaceMembers)]
        struct InSpace(Entity);

        #[derive(Component)]
        #[relationship_target(relationship = InSpace)]
        struct SpaceMembers(Vec<Entity>);

        #[derive(Component)]
        struct LinkedPane {
            space_id: Entity,
        }

        #[derive(Component)]
        struct BridgeRequest {
            session_id: u64,
        }

        #[cfg(test)]
        #[derive(Component)]
        struct TestOnlyForeignKey {
            space_id: String,
        }
    "#;

    let file = syn::parse_file(source).expect("parse fixture");
    let mut sites = BTreeSet::new();
    collect_file_sites(
        "crates/product/feature/example/src/lib.rs",
        &file.items,
        &mut sites,
    );

    assert!(sites.is_empty(), "expected no violations, found: {sites:?}");
    assert!(evaluate_foreign_key_ratchet(&sites, &BTreeSet::new()).is_empty());
}

#[test]
fn entity_relationships_exempts_serde_wire_and_persistence_dtos() {
    let source = r#"
        #[derive(Component, Serialize, Deserialize)]
        struct PersistedDraft {
            session_id: String,
        }

        #[derive(Component, serde::Deserialize)]
        struct RenameSpaceTool {
            space_id: String,
        }

        #[derive(Component, serde::Serialize)]
        struct SnapshotRecord {
            account_id: uuid::Uuid,
        }
    "#;

    let file = syn::parse_file(source).expect("parse fixture");
    let mut sites = BTreeSet::new();
    collect_file_sites(
        "crates/product/feature/example/src/lib.rs",
        &file.items,
        &mut sites,
    );

    assert!(
        sites.is_empty(),
        "expected serde DTOs to be exempt, found: {sites:?}"
    );
}

#[test]
fn entity_relationships_ratchet_is_shrink_only_and_allows_deleting_baseline_entries() {
    let kept = ForeignKeySite {
        rel_path: "crates/product/feature/a/src/lib.rs".to_string(),
        struct_name: "LegacyA".to_string(),
        field_name: "space_id".to_string(),
    };
    let deleted = ForeignKeySite {
        rel_path: "crates/product/feature/b/src/lib.rs".to_string(),
        struct_name: "LegacyB".to_string(),
        field_name: "session_id".to_string(),
    };
    let added = ForeignKeySite {
        rel_path: "crates/product/feature/c/src/lib.rs".to_string(),
        struct_name: "NewC".to_string(),
        field_name: "pane_id".to_string(),
    };

    let baseline = BTreeSet::from([kept.clone(), deleted]);
    let shrunk = BTreeSet::from([kept.clone()]);
    assert!(evaluate_foreign_key_ratchet(&shrunk, &baseline).is_empty());
    assert!(evaluate_foreign_key_ratchet(&BTreeSet::new(), &baseline).is_empty());

    let grown = BTreeSet::from([kept, added.clone()]);
    assert_eq!(evaluate_foreign_key_ratchet(&grown, &baseline), vec![added]);
}

fn frozen_baseline_sites() -> BTreeSet<ForeignKeySite> {
    FROZEN_BASELINE
        .iter()
        .map(|(rel_path, struct_name, field_name)| ForeignKeySite {
            rel_path: (*rel_path).to_string(),
            struct_name: (*struct_name).to_string(),
            field_name: (*field_name).to_string(),
        })
        .collect()
}

fn evaluate_foreign_key_ratchet(
    current: &BTreeSet<ForeignKeySite>,
    baseline: &BTreeSet<ForeignKeySite>,
) -> Vec<ForeignKeySite> {
    current.difference(baseline).cloned().collect()
}

fn collect_feature_foreign_key_sites(root: &Path) -> BTreeSet<ForeignKeySite> {
    let feature_dir = root.join("crates/product/feature");
    let mut sites = BTreeSet::new();
    walk(&feature_dir, &mut |path, source| {
        if is_non_production(path) {
            return;
        }
        let rel = path
            .strip_prefix(root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        collect_file_sites(&rel, &file.items, &mut sites);
    });
    sites
}

fn is_non_production(path: &Path) -> bool {
    if test_source(path) {
        return true;
    }
    if path.components().any(|component| {
        component
            .as_os_str()
            .to_str()
            .is_some_and(|name| matches!(name, "examples" | "benches" | "lints"))
    }) {
        return true;
    }
    let name = path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("");
    name == "build.rs" || name.ends_with("_test.rs") || name.ends_with("_tests.rs")
}

fn collect_file_sites(rel_path: &str, items: &[Item], sites: &mut BTreeSet<ForeignKeySite>) {
    for item in items {
        match item {
            Item::Struct(item_struct) if !cfg_test(&item_struct.attrs) => {
                audit_struct(rel_path, item_struct, sites);
            }
            Item::Mod(module) if !cfg_test(&module.attrs) => {
                if let Some((_, nested)) = &module.content {
                    collect_file_sites(rel_path, nested, sites);
                }
            }
            _ => {}
        }
    }
}

fn audit_struct(rel_path: &str, item_struct: &ItemStruct, sites: &mut BTreeSet<ForeignKeySite>) {
    if !derives_any_trait(&item_struct.attrs, &["Component"]) {
        return;
    }
    if derives_any_trait(&item_struct.attrs, &["Serialize", "Deserialize"]) {
        return;
    }
    let struct_name = item_struct.ident.to_string();
    for field in &item_struct.fields {
        if cfg_test(&field.attrs) {
            continue;
        }
        let Some(ident) = &field.ident else {
            continue;
        };
        let field_name = ident.to_string();
        if FOREIGN_KEY_FIELDS.contains(&field_name.as_str())
            && is_string_or_uuid_foreign_key_type(&field.ty)
        {
            sites.insert(ForeignKeySite {
                rel_path: rel_path.to_string(),
                struct_name: struct_name.clone(),
                field_name,
            });
        }
    }
}

fn derives_any_trait(attrs: &[Attribute], targets: &[&str]) -> bool {
    attrs
        .iter()
        .any(|attr| meta_derives_any_trait(&attr.meta, targets))
}

fn meta_derives_any_trait(meta: &Meta, targets: &[&str]) -> bool {
    let Meta::List(list) = meta else {
        return false;
    };
    if list.path.is_ident("cfg_attr") {
        let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
        let Ok(items) = parser.parse2(list.tokens.clone()) else {
            return false;
        };
        let Some(condition) = items.first() else {
            return false;
        };
        if is_test_condition(condition) {
            return false;
        }
        return items
            .iter()
            .skip(1)
            .any(|nested| meta_derives_any_trait(nested, targets));
    }
    if !list.path.is_ident("derive") {
        return false;
    }
    let parser = Punctuated::<SynPath, Token![,]>::parse_terminated;
    let Ok(paths) = parser.parse2(list.tokens.clone()) else {
        return false;
    };
    paths.iter().any(|path| {
        path.segments
            .last()
            .is_some_and(|segment| targets.contains(&segment.ident.to_string().as_str()))
    })
}

fn is_test_condition(meta: &Meta) -> bool {
    if meta.path().is_ident("test") {
        return true;
    }
    let Meta::List(list) = meta else {
        return false;
    };
    if !list.path.is_ident("all") {
        return false;
    }
    let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
    let Ok(items) = parser.parse2(list.tokens.clone()) else {
        return false;
    };
    items.iter().any(is_test_condition)
}

fn is_string_or_uuid_foreign_key_type(ty: &Type) -> bool {
    match ty {
        Type::Path(type_path) => {
            let Some(segment) = type_path.path.segments.last() else {
                return false;
            };
            let ident = segment.ident.to_string();
            if FOREIGN_KEY_TYPE_NAMES.contains(&ident.as_str()) {
                return true;
            }
            if let PathArguments::AngleBracketed(args) = &segment.arguments {
                for arg in &args.args {
                    if let GenericArgument::Type(inner) = arg
                        && is_string_or_uuid_foreign_key_type(inner)
                    {
                        return true;
                    }
                }
            }
            false
        }
        Type::Tuple(tuple) => tuple.elems.iter().any(is_string_or_uuid_foreign_key_type),
        Type::Array(array) => is_string_or_uuid_foreign_key_type(&array.elem),
        Type::Slice(slice) => is_string_or_uuid_foreign_key_type(&slice.elem),
        Type::Reference(reference) => is_string_or_uuid_foreign_key_type(&reference.elem),
        Type::Paren(paren) => is_string_or_uuid_foreign_key_type(&paren.elem),
        Type::Group(group) => is_string_or_uuid_foreign_key_type(&group.elem),
        _ => false,
    }
}
