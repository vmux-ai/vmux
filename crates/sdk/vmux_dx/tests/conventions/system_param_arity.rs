use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::{Attribute, Fields, File, Item, Meta, Token, Type};

use super::Workspace;

const BASELINE_REL_PATH: &str =
    "crates/sdk/vmux_dx/tests/conventions/single_field_system_param.baseline";

#[test]
fn single_field_system_params_do_not_exceed_baseline() {
    let root = Workspace::current().0;
    let baseline_path = root.join(BASELINE_REL_PATH);
    let baseline_text = fs::read_to_string(&baseline_path).unwrap_or_else(|error| {
        panic!("failed to read {}: {error}", baseline_path.display());
    });
    let baseline =
        parse_baseline(&baseline_text).expect("valid single_field_system_param.baseline");
    let current = collect_workspace_single_field_system_params(&root);

    let added = find_new_violations(&current, &baseline);
    assert!(
        added.is_empty(),
        "new single-field `#[derive(SystemParam)]` struct(s) detected (<= 1 non-PhantomData field); inline the Query/Res/Commands parameter directly or use message/system-driven ECS instead:\n{}",
        added.join("\n")
    );

    let stale = find_stale_baseline_entries(&current, &baseline);
    assert!(
        stale.is_empty(),
        "stale entries in {BASELINE_REL_PATH}; remove retired entries so the shrink-only baseline strictly shrinks toward 0:\n{}",
        stale.join("\n")
    );
}

#[test]
fn single_field_system_param_baseline_is_sorted_valid_and_does_not_grow() {
    let root = Workspace::current().0;
    let baseline_path = root.join(BASELINE_REL_PATH);
    let current_text = fs::read_to_string(&baseline_path).unwrap_or_else(|error| {
        panic!("failed to read {}: {error}", baseline_path.display());
    });
    let current = parse_baseline(&current_text).expect("valid single_field_system_param.baseline");

    if let Some(base_text) = load_base_file(&root, BASELINE_REL_PATH) {
        let base =
            parse_baseline(&base_text).expect("valid base single_field_system_param.baseline");
        let added = evaluate_baseline_growth(&current, &base);
        assert!(
            added.is_empty(),
            "do not add entries to {BASELINE_REL_PATH}; this baseline is shrink-only:\n{}",
            added.join("\n")
        );
    }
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

#[test]
fn single_field_system_param_ratchet_rejects_new_entries_stale_entries_and_baseline_growth() {
    let baseline = parse_baseline("crates/a/src/p.rs::Alpha\ncrates/b/src/p.rs::Beta\n")
        .expect("valid baseline");

    assert!(find_new_violations(&baseline, &baseline).is_empty());
    assert!(find_stale_baseline_entries(&baseline, &baseline).is_empty());

    let with_new = BTreeSet::from([
        "crates/a/src/p.rs::Alpha".to_string(),
        "crates/b/src/p.rs::Beta".to_string(),
        "crates/c/src/p.rs::Gamma".to_string(),
    ]);
    assert_eq!(
        find_new_violations(&with_new, &baseline),
        vec!["crates/c/src/p.rs::Gamma".to_string()]
    );

    let retired = BTreeSet::from(["crates/a/src/p.rs::Alpha".to_string()]);
    assert!(find_new_violations(&retired, &baseline).is_empty());
    assert_eq!(
        find_stale_baseline_entries(&retired, &baseline),
        vec!["crates/b/src/p.rs::Beta".to_string()]
    );

    let shrunk_baseline =
        parse_baseline("crates/a/src/p.rs::Alpha\n").expect("valid shrunk baseline");
    assert!(evaluate_baseline_growth(&shrunk_baseline, &baseline).is_empty());

    let grown_baseline = parse_baseline(
        "crates/a/src/p.rs::Alpha\ncrates/b/src/p.rs::Beta\ncrates/c/src/p.rs::Gamma\n",
    )
    .expect("valid grown baseline");
    assert_eq!(
        evaluate_baseline_growth(&grown_baseline, &baseline),
        vec!["crates/c/src/p.rs::Gamma".to_string()]
    );

    let promoted_base =
        parse_baseline("crates/b/src/p.rs::Beta\ncrates/product/vmux_demo/src/p.rs::Alpha\n")
            .expect("valid promoted base");
    let promoted =
        parse_baseline("crates/b/src/p.rs::Beta\ncrates/sdk/vmux_demo/src/p.rs::Alpha\n")
            .expect("valid promoted");
    assert!(evaluate_baseline_growth(&promoted, &promoted_base).is_empty());

    let promoted_duplicated = parse_baseline(
        "crates/b/src/p.rs::Beta\ncrates/product/vmux_demo/src/p.rs::Alpha\ncrates/sdk/vmux_demo/src/p.rs::Alpha\n",
    )
    .expect("valid promoted duplicated");
    assert_eq!(
        evaluate_baseline_growth(&promoted_duplicated, &promoted_base).len(),
        1
    );

    assert!(parse_baseline("crates/b/src/p.rs::B\ncrates/a/src/p.rs::A\n").is_err());
    assert!(parse_baseline("crates/a/src/p.rs::A\ncrates/a/src/p.rs::A\n").is_err());
    assert!(parse_baseline("crates/a/src/p.rs\n").is_err());
    assert!(parse_baseline("crates/a/src/p.rs::\n").is_err());
    assert!(parse_baseline("::Alpha\n").is_err());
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

fn find_new_violations(current: &BTreeSet<String>, baseline: &BTreeSet<String>) -> Vec<String> {
    current.difference(baseline).cloned().collect()
}

fn find_stale_baseline_entries(
    current: &BTreeSet<String>,
    baseline: &BTreeSet<String>,
) -> Vec<String> {
    baseline.difference(current).cloned().collect()
}

fn evaluate_baseline_growth(current: &BTreeSet<String>, base: &BTreeSet<String>) -> Vec<String> {
    current
        .iter()
        .filter(|entry| !has_base_entry(entry, current, base))
        .cloned()
        .collect()
}

fn has_base_entry(entry: &str, current: &BTreeSet<String>, base: &BTreeSet<String>) -> bool {
    if base.contains(entry) {
        return true;
    }
    let Some(rest) = entry.strip_prefix("crates/sdk/") else {
        return false;
    };
    for old_prefix in ["crates/product/", "crates/product/feature/"] {
        let old_entry = format!("{old_prefix}{rest}");
        if !current.contains(&old_entry) && base.contains(&old_entry) {
            return true;
        }
    }
    false
}

fn parse_baseline(content: &str) -> Result<BTreeSet<String>, String> {
    let mut entries = BTreeSet::new();
    let mut previous: Option<&str> = None;
    for (index, raw_line) in content.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let Some((path, struct_name)) = line.split_once("::") else {
            return Err(format!(
                "line {}: invalid baseline entry `{line}` (expected `<relative_path>::<StructName>`)",
                index + 1
            ));
        };
        if path.is_empty()
            || !path.ends_with(".rs")
            || struct_name.is_empty()
            || struct_name.contains("::")
        {
            return Err(format!(
                "line {}: invalid baseline entry `{line}` (expected `<relative_path>::<StructName>`)",
                index + 1
            ));
        }
        if let Some(prev) = previous
            && line <= prev
        {
            return Err(format!(
                "line {}: baseline must be strictly sorted and deduplicated (`{line}` after `{prev}`)",
                index + 1
            ));
        }
        previous = Some(line);
        entries.insert(line.to_string());
    }
    Ok(entries)
}

fn load_base_file(root: &Path, rel: &str) -> Option<String> {
    let base_ref = resolve_base_ref(root);
    let output = Command::new("git")
        .args(["show", &format!("{base_ref}:{rel}")])
        .current_dir(root)
        .output()
        .ok()?;
    if output.status.success() {
        return String::from_utf8(output.stdout).ok();
    }
    None
}

fn resolve_base_ref(root: &Path) -> String {
    Command::new("git")
        .args(["merge-base", "origin/main", "HEAD"])
        .current_dir(root)
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| String::from("origin/main"))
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
