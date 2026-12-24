use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::{Attribute, Fields, File, Item, Meta, Token, Type};

use super::Workspace;

const BASELINE_REL_PATH: &str =
    "crates/sdk/vmux_dx/tests/conventions/single_field_system_param.baseline";

#[test]
fn production_sources_have_zero_single_field_system_params() {
    let root = Workspace::current().0;
    let baseline_path = root.join(BASELINE_REL_PATH);
    assert!(
        !baseline_path.exists(),
        "{} must remain deleted; production sources are permanently locked at 0 single-field `#[derive(SystemParam)]` structs (VMX-1011)",
        baseline_path.display()
    );
    let current = collect_workspace_single_field_system_params(&root);
    let violations: Vec<String> = current.into_iter().collect();

    assert!(
        violations.is_empty(),
        "production sources in crates/**/src/ are permanently locked at 0 single-field `#[derive(SystemParam)]` structs (VMX-1011); inline the Query/Res/Commands parameter directly or use message/system-driven ECS instead:\n{}",
        violations.join("\n")
    );
}

#[test]
fn single_field_system_param_audit_flags_zero_and_one_field_structs_and_allows_cohesive_params() {
    let source = r#"
        use std::marker::PhantomData;

        #[derive(SystemParam)]
        struct UnitParam;

        #[derive(SystemParam)]
        struct EmptyNamed {}

        #[derive(SystemParam)]
        struct SingleQuery<'w, 's> {
            query: Query<'w, 's, &'static Foo>,
        }

        #[derive(bevy_ecs::system::SystemParam)]
        struct SingleTuple<'w>(Res<'w, Bar>);

        #[derive(SystemParam)]
        struct QueryWithPhantom<'w, 's, T: Send + Sync + 'static> {
            query: Query<'w, 's, &'static T>,
            _marker: PhantomData<T>,
        }

        #[derive(SystemParam)]
        struct QualifiedPhantom<'w, T: Send + Sync + 'static> {
            res: Res<'w, Bar>,
            _marker: core::marker::PhantomData<T>,
        }

        #[cfg_attr(not(test), derive(SystemParam))]
        struct CfgAttrSingle<'w> {
            commands: Commands<'w, 'w>,
        }

        #[derive(SystemParam)]
        struct CohesiveParam<'w, 's> {
            query: Query<'w, 's, &'static Foo>,
            res: Res<'w, Bar>,
        }

        #[derive(SystemParam)]
        struct CohesiveTuple<'w, 's>(Commands<'w, 's>, ResMut<'w, Bar>);

        #[derive(Component)]
        struct NotASystemParam(u32);

        #[cfg(test)]
        #[derive(SystemParam)]
        struct TestOnlyStruct<'w> {
            res: Res<'w, Bar>,
        }

        #[cfg_attr(test, derive(SystemParam))]
        struct CfgTestDerive<'w> {
            res: Res<'w, Bar>,
        }

        #[cfg(test)]
        mod tests {
            #[derive(SystemParam)]
            struct InTestMod<'w> {
                res: Res<'w, Bar>,
            }
        }
    "#;
    let file = syn::parse_file(source).expect("parse fixture");
    let found = collect_file_single_field_system_params("crates/demo/src/lib.rs", &file);
    assert_eq!(
        found,
        BTreeSet::from([
            "crates/demo/src/lib.rs::CfgAttrSingle".to_string(),
            "crates/demo/src/lib.rs::EmptyNamed".to_string(),
            "crates/demo/src/lib.rs::QualifiedPhantom".to_string(),
            "crates/demo/src/lib.rs::QueryWithPhantom".to_string(),
            "crates/demo/src/lib.rs::SingleQuery".to_string(),
            "crates/demo/src/lib.rs::SingleTuple".to_string(),
            "crates/demo/src/lib.rs::UnitParam".to_string(),
        ])
    );

    let test_only_file = syn::parse_file(
        r#"
        #![cfg(test)]

        #[derive(SystemParam)]
        struct WholeFileTest<'w> {
            res: Res<'w, Bar>,
        }
        "#,
    )
    .expect("parse test-only file");
    assert!(
        collect_file_single_field_system_params("crates/demo/src/test_only.rs", &test_only_file)
            .is_empty()
    );
}

fn collect_workspace_single_field_system_params(root: &Path) -> BTreeSet<String> {
    let mut entries = BTreeSet::new();
    walk_production_sources(&root.join("crates"), root, &mut |rel_path, source| {
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        entries.extend(collect_file_single_field_system_params(&rel, &file));
    });
    entries
}

fn collect_file_single_field_system_params(rel: &str, file: &File) -> BTreeSet<String> {
    let mut entries = BTreeSet::new();
    if is_test_only_cfg(&file.attrs) {
        return entries;
    }
    collect_items(rel, &file.items, &mut entries);
    entries
}

fn collect_items(rel: &str, items: &[Item], entries: &mut BTreeSet<String>) {
    for item in items {
        match item {
            Item::Mod(module) if !is_test_only_cfg(&module.attrs) => {
                if let Some((_, nested)) = &module.content {
                    collect_items(rel, nested, entries);
                }
            }
            Item::Struct(item_struct)
                if !is_test_only_cfg(&item_struct.attrs)
                    && has_system_param_derive(&item_struct.attrs)
                    && non_phantom_field_count(&item_struct.fields) <= 1 =>
            {
                entries.insert(format!("{rel}::{}", item_struct.ident));
            }
            _ => {}
        }
    }
}

fn has_system_param_derive(attrs: &[Attribute]) -> bool {
    attrs
        .iter()
        .any(|attr| meta_derives_system_param(&attr.meta))
}

fn meta_derives_system_param(meta: &Meta) -> bool {
    let Meta::List(list) = meta else {
        return false;
    };
    let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
    let Ok(items) = parser.parse2(list.tokens.clone()) else {
        return false;
    };
    if list.path.is_ident("derive") {
        return items.iter().any(|item| {
            item.path()
                .segments
                .last()
                .is_some_and(|segment| segment.ident == "SystemParam")
        });
    }
    if list.path.is_ident("cfg_attr") {
        let Some(condition) = items.first() else {
            return false;
        };
        if cfg_requires_test(condition) {
            return false;
        }
        return items.iter().skip(1).any(meta_derives_system_param);
    }
    false
}

fn non_phantom_field_count(fields: &Fields) -> usize {
    fields
        .iter()
        .filter(|field| !is_test_only_cfg(&field.attrs) && !is_phantom_data_type(&field.ty))
        .count()
}

fn is_phantom_data_type(ty: &Type) -> bool {
    match ty {
        Type::Group(group) => is_phantom_data_type(&group.elem),
        Type::Paren(paren) => is_phantom_data_type(&paren.elem),
        Type::Path(path) => path
            .path
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "PhantomData"),
        _ => false,
    }
}

fn is_test_only_cfg(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        if attr.path().is_ident("test") {
            return true;
        }
        if !attr.path().is_ident("cfg") {
            return false;
        }
        let Meta::List(list) = &attr.meta else {
            return false;
        };
        let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
        let Ok(items) = parser.parse2(list.tokens.clone()) else {
            return false;
        };
        items.len() == 1 && cfg_requires_test(&items[0])
    })
}

fn cfg_requires_test(meta: &Meta) -> bool {
    if meta.path().is_ident("test") {
        return true;
    }
    let Meta::List(list) = meta else {
        return false;
    };
    if list.path.is_ident("not") {
        return false;
    }
    let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
    let Ok(items) = parser.parse2(list.tokens.clone()) else {
        return false;
    };
    if list.path.is_ident("all") {
        return items.iter().any(cfg_requires_test);
    }
    if list.path.is_ident("any") {
        return !items.is_empty() && items.iter().all(cfg_requires_test);
    }
    false
}

fn walk_production_sources(dir: &Path, root: &Path, visit_file: &mut impl FnMut(&Path, &str)) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        if path.is_dir() {
            if matches!(
                name,
                "target" | "tests" | "examples" | "benches" | "patches" | "lints"
            ) {
                continue;
            }
            walk_production_sources(&path, root, visit_file);
            continue;
        }
        if !name.ends_with(".rs")
            || name == "build.rs"
            || name == "tests.rs"
            || name.ends_with("_test.rs")
            || name.ends_with("_tests.rs")
        {
            continue;
        }
        let Ok(rel) = path.strip_prefix(root) else {
            continue;
        };
        if let Ok(source) = fs::read_to_string(&path) {
            visit_file(rel, &source);
        }
    }
}
