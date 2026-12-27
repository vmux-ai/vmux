use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::{Attribute, Fields, File, Item, Meta, Token, Type};

use super::Workspace;

const SINGLE_FIELD_BASELINE_REL_PATH: &str =
    "crates/sdk/vmux_dx/tests/conventions/single_field_system_param.baseline";
const THIN_BASELINE_REL_PATH: &str =
    "crates/sdk/vmux_dx/tests/conventions/thin_system_param.baseline";
const OVERSIZED_BASELINE_REL_PATH: &str =
    "crates/sdk/vmux_dx/tests/conventions/oversized_system_param.baseline";

const THIN_FIELD_COUNT: usize = 2;
const OVERSIZED_FIELD_THRESHOLD: usize = 15;

#[derive(Default)]
struct SystemParamArityAudit {
    single_field: BTreeSet<String>,
    thin: BTreeSet<String>,
    oversized: BTreeSet<String>,
}

#[test]
fn production_sources_have_zero_single_field_system_params() {
    let root = Workspace::current().0;
    let baseline_path = root.join(SINGLE_FIELD_BASELINE_REL_PATH);
    assert!(
        !baseline_path.exists(),
        "{} must remain deleted; production sources are permanently locked at 0 single-field `#[derive(SystemParam)]` structs (VMX-1011)",
        baseline_path.display()
    );
    let current = collect_workspace_system_params(&root).single_field;
    let violations: Vec<String> = current.into_iter().collect();

    assert!(
        violations.is_empty(),
        "production sources in crates/**/src/ are permanently locked at 0 single-field `#[derive(SystemParam)]` structs (VMX-1011); inline the Query/Res/Commands parameter directly or use message/system-driven ECS instead:\n{}",
        violations.join("\n")
    );
}

#[test]
fn thin_system_params_do_not_exceed_baseline() {
    let root = Workspace::current().0;
    let baseline = read_baseline(&root, THIN_BASELINE_REL_PATH);
    let current = collect_workspace_system_params(&root).thin;

    let added = find_new_violations(&current, &baseline);
    assert!(
        added.is_empty(),
        "new 2-field `#[derive(SystemParam)]` wrapper(s) detected (== {THIN_FIELD_COUNT} non-PhantomData fields); inline the parameters directly into the system signature or extract a cohesive multi-field SystemParam (shrink-only baseline in {THIN_BASELINE_REL_PATH}):\n{}",
        added.join("\n")
    );

    let stale = find_stale_baseline_entries(&current, &baseline);
    assert!(
        stale.is_empty(),
        "stale entries in {THIN_BASELINE_REL_PATH}; remove retired entries so the shrink-only baseline strictly shrinks:\n{}",
        stale.join("\n")
    );
}

#[test]
fn thin_system_param_baseline_is_sorted_valid_and_does_not_grow() {
    let root = Workspace::current().0;
    let current = read_baseline(&root, THIN_BASELINE_REL_PATH);

    if let Some(base_text) = load_base_file(&root, THIN_BASELINE_REL_PATH) {
        let base = parse_baseline(&base_text)
            .unwrap_or_else(|error| panic!("valid base {THIN_BASELINE_REL_PATH}: {error}"));
        let added = evaluate_baseline_growth(&current, &base);
        assert!(
            added.is_empty(),
            "do not add entries to {THIN_BASELINE_REL_PATH}; this baseline is shrink-only:\n{}",
            added.join("\n")
        );
    }
}

#[test]
fn production_sources_have_zero_oversized_system_params() {
    let root = Workspace::current().0;
    let baseline_path = root.join(OVERSIZED_BASELINE_REL_PATH);
    assert!(
        !baseline_path.exists(),
        "{} must remain deleted; production sources are permanently locked at 0 oversized `#[derive(SystemParam)]` structs (>= {OVERSIZED_FIELD_THRESHOLD} non-PhantomData fields, VMX-1045)",
        baseline_path.display()
    );
    let current = collect_workspace_system_params(&root).oversized;
    let violations: Vec<String> = current.into_iter().collect();

    assert!(
        violations.is_empty(),
        "production sources in crates/**/src/ are permanently locked at 0 oversized `#[derive(SystemParam)]` structs (>= {OVERSIZED_FIELD_THRESHOLD} non-PhantomData fields, VMX-1045); split into cohesive domain-scoped SystemParams or separate systems:\n{}",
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
    let found = collect_file_system_params("crates/demo/src/lib.rs", &file).single_field;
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
        collect_file_system_params("crates/demo/src/test_only.rs", &test_only_file)
            .single_field
            .is_empty()
    );
}

#[test]
fn thin_system_param_audit_flags_two_field_structs_and_allows_three_field_params() {
    let source = r#"
        use std::marker::PhantomData;

        #[derive(SystemParam)]
        struct SingleOnly<'w> {
            res: Res<'w, Bar>,
        }

        #[derive(SystemParam)]
        struct ThinNamed<'w, 's> {
            query: Query<'w, 's, &'static Foo>,
            res: Res<'w, Bar>,
        }

        #[derive(bevy_ecs::system::SystemParam)]
        struct ThinTuple<'w, 's>(Commands<'w, 's>, ResMut<'w, Bar>);

        #[derive(SystemParam)]
        struct ThinWithPhantom<'w, 's, T: Send + Sync + 'static> {
            query: Query<'w, 's, &'static T>,
            res: Res<'w, Bar>,
            _marker: PhantomData<T>,
        }

        #[cfg_attr(not(test), derive(SystemParam))]
        struct CfgAttrThin<'w, 's> {
            commands: Commands<'w, 's>,
            res: Res<'w, Bar>,
            _marker: core::marker::PhantomData<Foo>,
        }

        #[derive(SystemParam)]
        struct CohesiveThreeField<'w, 's> {
            commands: Commands<'w, 's>,
            query: Query<'w, 's, &'static Foo>,
            res: Res<'w, Bar>,
        }

        #[derive(Component)]
        struct TwoFieldComponent {
            a: u32,
            b: u32,
        }

        #[cfg(test)]
        #[derive(SystemParam)]
        struct TestOnlyThin<'w, 's> {
            commands: Commands<'w, 's>,
            res: Res<'w, Bar>,
        }

        #[cfg_attr(test, derive(SystemParam))]
        struct CfgTestThin<'w, 's> {
            commands: Commands<'w, 's>,
            res: Res<'w, Bar>,
        }

        #[cfg(test)]
        mod tests {
            #[derive(SystemParam)]
            struct InTestModThin<'w, 's> {
                commands: Commands<'w, 's>,
                res: Res<'w, Bar>,
            }
        }
    "#;
    let file = syn::parse_file(source).expect("parse thin fixture");
    let found = collect_file_system_params("crates/demo/src/lib.rs", &file);
    assert_eq!(
        found.thin,
        BTreeSet::from([
            "crates/demo/src/lib.rs::CfgAttrThin".to_string(),
            "crates/demo/src/lib.rs::ThinNamed".to_string(),
            "crates/demo/src/lib.rs::ThinTuple".to_string(),
            "crates/demo/src/lib.rs::ThinWithPhantom".to_string(),
        ])
    );
    assert!(found.oversized.is_empty());

    let test_only_file = syn::parse_file(
        r#"
        #![cfg(test)]

        #[derive(SystemParam)]
        struct WholeFileThin<'w, 's> {
            commands: Commands<'w, 's>,
            res: Res<'w, Bar>,
        }
        "#,
    )
    .expect("parse test-only thin file");
    assert!(
        collect_file_system_params("crates/demo/src/test_only.rs", &test_only_file)
            .thin
            .is_empty()
    );
}

#[test]
fn oversized_system_param_audit_flags_fifteen_plus_fields_and_allows_fourteen_field_params() {
    let source = r#"
        use std::marker::PhantomData;

        #[derive(SystemParam)]
        struct FourteenAllowed<'w>(
            Res<'w, A>, Res<'w, B>, Res<'w, C>, Res<'w, D>, Res<'w, E>,
            Res<'w, F>, Res<'w, G>, Res<'w, H>, Res<'w, I>, Res<'w, J>,
            Res<'w, K>, Res<'w, L>, Res<'w, M>, Res<'w, N>,
        );

        #[derive(SystemParam)]
        struct FourteenWithPhantom<'w, T: Send + Sync + 'static>(
            Res<'w, A>, Res<'w, B>, Res<'w, C>, Res<'w, D>, Res<'w, E>,
            Res<'w, F>, Res<'w, G>, Res<'w, H>, Res<'w, I>, Res<'w, J>,
            Res<'w, K>, Res<'w, L>, Res<'w, M>, Res<'w, N>,
            PhantomData<T>,
        );

        #[derive(SystemParam)]
        struct FifteenFlagged<'w> {
            f01: Res<'w, A>, f02: Res<'w, B>, f03: Res<'w, C>, f04: Res<'w, D>, f05: Res<'w, E>,
            f06: Res<'w, F>, f07: Res<'w, G>, f08: Res<'w, H>, f09: Res<'w, I>, f10: Res<'w, J>,
            f11: Res<'w, K>, f12: Res<'w, L>, f13: Res<'w, M>, f14: Res<'w, N>, f15: Res<'w, O>,
        }

        #[cfg_attr(not(test), derive(bevy_ecs::system::SystemParam))]
        struct SixteenFlagged<'w, T: Send + Sync + 'static>(
            Res<'w, A>, Res<'w, B>, Res<'w, C>, Res<'w, D>, Res<'w, E>,
            Res<'w, F>, Res<'w, G>, Res<'w, H>, Res<'w, I>, Res<'w, J>,
            Res<'w, K>, Res<'w, L>, Res<'w, M>, Res<'w, N>, Res<'w, O>,
            Res<'w, P>, core::marker::PhantomData<T>,
        );

        #[cfg(test)]
        #[derive(SystemParam)]
        struct TestOnlyOversized<'w>(
            Res<'w, A>, Res<'w, B>, Res<'w, C>, Res<'w, D>, Res<'w, E>,
            Res<'w, F>, Res<'w, G>, Res<'w, H>, Res<'w, I>, Res<'w, J>,
            Res<'w, K>, Res<'w, L>, Res<'w, M>, Res<'w, N>, Res<'w, O>,
        );

        #[cfg(test)]
        mod tests {
            #[derive(SystemParam)]
            struct InTestModOversized<'w>(
                Res<'w, A>, Res<'w, B>, Res<'w, C>, Res<'w, D>, Res<'w, E>,
                Res<'w, F>, Res<'w, G>, Res<'w, H>, Res<'w, I>, Res<'w, J>,
                Res<'w, K>, Res<'w, L>, Res<'w, M>, Res<'w, N>, Res<'w, O>,
            );
        }
    "#;
    let file = syn::parse_file(source).expect("parse oversized fixture");
    let found = collect_file_system_params("crates/demo/src/lib.rs", &file);
    assert_eq!(
        found.oversized,
        BTreeSet::from([
            "crates/demo/src/lib.rs::FifteenFlagged".to_string(),
            "crates/demo/src/lib.rs::SixteenFlagged".to_string(),
        ])
    );
    assert!(found.single_field.is_empty());
    assert!(found.thin.is_empty());

    let test_only_file = syn::parse_file(
        r#"
        #![cfg(test)]

        #[derive(SystemParam)]
        struct WholeFileOversized<'w>(
            Res<'w, A>, Res<'w, B>, Res<'w, C>, Res<'w, D>, Res<'w, E>,
            Res<'w, F>, Res<'w, G>, Res<'w, H>, Res<'w, I>, Res<'w, J>,
            Res<'w, K>, Res<'w, L>, Res<'w, M>, Res<'w, N>, Res<'w, O>,
        );
        "#,
    )
    .expect("parse test-only oversized file");
    assert!(
        collect_file_system_params("crates/demo/src/test_only.rs", &test_only_file)
            .oversized
            .is_empty()
    );
}

#[test]
fn system_param_ratchet_rejects_new_entries_stale_entries_and_baseline_growth() {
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

fn read_baseline(root: &Path, rel_path: &str) -> BTreeSet<String> {
    let path = root.join(rel_path);
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()));
    parse_baseline(&text).unwrap_or_else(|error| panic!("valid {rel_path}: {error}"))
}

fn collect_workspace_system_params(root: &Path) -> SystemParamArityAudit {
    let mut audit = SystemParamArityAudit::default();
    walk_production_sources(&root.join("crates"), root, &mut |rel_path, source| {
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        let file_audit = collect_file_system_params(&rel, &file);
        audit.single_field.extend(file_audit.single_field);
        audit.thin.extend(file_audit.thin);
        audit.oversized.extend(file_audit.oversized);
    });
    audit
}

fn collect_file_system_params(rel: &str, file: &File) -> SystemParamArityAudit {
    let mut audit = SystemParamArityAudit::default();
    if is_test_only_cfg(&file.attrs) {
        return audit;
    }
    collect_items(rel, &file.items, &mut audit);
    audit
}

fn collect_items(rel: &str, items: &[Item], audit: &mut SystemParamArityAudit) {
    for item in items {
        match item {
            Item::Mod(module) if !is_test_only_cfg(&module.attrs) => {
                if let Some((_, nested)) = &module.content {
                    collect_items(rel, nested, audit);
                }
            }
            Item::Struct(item_struct)
                if !is_test_only_cfg(&item_struct.attrs)
                    && has_system_param_derive(&item_struct.attrs) =>
            {
                let count = non_phantom_field_count(&item_struct.fields);
                let entry = format!("{rel}::{}", item_struct.ident);
                if count <= 1 {
                    audit.single_field.insert(entry);
                } else if count == THIN_FIELD_COUNT {
                    audit.thin.insert(entry);
                } else if count >= OVERSIZED_FIELD_THRESHOLD {
                    audit.oversized.insert(entry);
                }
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
    if let Some(rest) = entry.strip_prefix("crates/sdk/") {
        for old_prefix in ["crates/product/", "crates/product/feature/"] {
            let old_entry = format!("{old_prefix}{rest}");
            if !current.contains(&old_entry) && base.contains(&old_entry) {
                return true;
            }
        }
    }
    if let Some(rest) = entry.strip_prefix("crates/product/app/") {
        let old_entry = format!("crates/product/{rest}");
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
