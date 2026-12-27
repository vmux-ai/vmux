use std::collections::BTreeSet;
use std::sync::OnceLock;

use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::{Attribute, Fields, File, Item, Meta, Token, Type};

use super::support::ast::{cfg_requires_test, is_test_only_cfg_or_test};
use super::support::ratchet::{
    assert_set_baseline_not_grown_vs_merge_base, evaluate_set_baseline_growth,
    parse_sorted_entries, read_baseline_file,
};
use super::support::workspace_index;

static WORKSPACE_SYSTEM_PARAMS: OnceLock<SystemParamArityAudit> = OnceLock::new();

const SYSTEM_PARAMS_BASELINE_REL_PATH: &str =
    "crates/sdk/vmux_dx/tests/conventions/system_params.baseline";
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
    all: BTreeSet<String>,
    single_field: BTreeSet<String>,
    thin: BTreeSet<String>,
    oversized: BTreeSet<String>,
}

#[test]
fn system_params_do_not_exceed_baseline() {
    let baseline = parse_sorted_entries(
        &read_baseline_file(SYSTEM_PARAMS_BASELINE_REL_PATH),
        false,
        validate_pipe_struct_entry,
    )
    .expect("valid system_params.baseline");
    let current = &collect_workspace_system_params().all;

    let errors = evaluate_system_param_lock(current, &baseline);
    assert!(errors.is_empty(), "{}", errors.join("\n\n"));
}

#[test]
fn system_params_baseline_is_sorted_valid_and_does_not_grow() {
    assert_set_baseline_not_grown_vs_merge_base(
        SYSTEM_PARAMS_BASELINE_REL_PATH,
        false,
        true,
        validate_pipe_struct_entry,
    );
}

#[test]
fn production_sources_have_zero_single_field_system_params() {
    let baseline_path = workspace_index()
        .root()
        .join(SINGLE_FIELD_BASELINE_REL_PATH);
    assert!(
        !baseline_path.exists(),
        "{} must remain deleted; production sources are permanently locked at 0 single-field `#[derive(SystemParam)]` structs (VMX-1011)",
        baseline_path.display()
    );
    let violations: Vec<String> = collect_workspace_system_params()
        .single_field
        .iter()
        .cloned()
        .collect();

    assert!(
        violations.is_empty(),
        "production sources in crates/**/src/ are permanently locked at 0 single-field `#[derive(SystemParam)]` structs (VMX-1011); inline the Query/Res/Commands parameter directly or use message/system-driven ECS instead:\n{}",
        violations.join("\n")
    );
}

#[test]
fn thin_system_params_do_not_exceed_baseline() {
    let baseline = parse_sorted_entries(
        &read_baseline_file(THIN_BASELINE_REL_PATH),
        false,
        validate_struct_entry,
    )
    .expect("valid thin_system_param.baseline");
    let current = &collect_workspace_system_params().thin;

    let added: Vec<String> = current.difference(&baseline).cloned().collect();
    assert!(
        added.is_empty(),
        "new 2-field `#[derive(SystemParam)]` wrapper(s) detected (== {THIN_FIELD_COUNT} non-PhantomData fields); inline the parameters directly into the system signature or extract a cohesive multi-field SystemParam (shrink-only baseline in {THIN_BASELINE_REL_PATH}):\n{}",
        added.join("\n")
    );

    let stale: Vec<String> = baseline.difference(current).cloned().collect();
    assert!(
        stale.is_empty(),
        "stale entries in {THIN_BASELINE_REL_PATH}; remove retired entries so the shrink-only baseline strictly shrinks:\n{}",
        stale.join("\n")
    );
}

#[test]
fn thin_system_param_baseline_is_sorted_valid_and_does_not_grow() {
    assert_set_baseline_not_grown_vs_merge_base(
        THIN_BASELINE_REL_PATH,
        false,
        true,
        validate_struct_entry,
    );
}

#[test]
fn production_sources_have_zero_oversized_system_params() {
    let baseline_path = workspace_index().root().join(OVERSIZED_BASELINE_REL_PATH);
    assert!(
        !baseline_path.exists(),
        "{} must remain deleted; production sources are permanently locked at 0 oversized `#[derive(SystemParam)]` structs (>= {OVERSIZED_FIELD_THRESHOLD} non-PhantomData fields, VMX-1045)",
        baseline_path.display()
    );
    let violations: Vec<String> = collect_workspace_system_params()
        .oversized
        .iter()
        .cloned()
        .collect();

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
fn system_param_lock_rejects_new_allows_query_data_ignores_cfg_test_and_enforces_shrink_only() {
    let source = r#"
        #[derive(SystemParam)]
        struct ExistingParam<'w, 's> {
            a: Res<'w, A>,
            b: Query<'w, 's, &'static B>,
            c: Commands<'w, 's>,
        }

        #[derive(bevy_ecs::system::SystemParam)]
        struct NewQualifiedParam<'w>(Res<'w, A>, Res<'w, B>, Res<'w, C>);

        #[cfg_attr(not(test), derive(SystemParam))]
        struct NewCfgAttrParam<'w> {
            a: Res<'w, A>,
            b: Res<'w, B>,
            c: Res<'w, C>,
        }

        #[derive(QueryData)]
        struct AllowedQueryData {
            a: &'static A,
            b: &'static B,
        }

        #[derive(bevy_ecs::query::QueryData)]
        struct AllowedQualifiedQueryData {
            a: &'static A,
            b: &'static B,
        }

        #[cfg(test)]
        #[derive(SystemParam)]
        struct IgnoredCfgTestParam<'w>(Res<'w, A>, Res<'w, B>, Res<'w, C>);

        #[cfg_attr(test, derive(SystemParam))]
        struct IgnoredCfgAttrTestParam<'w>(Res<'w, A>, Res<'w, B>, Res<'w, C>);

        #[cfg(test)]
        mod tests {
            #[derive(SystemParam)]
            struct IgnoredInTestMod<'w>(Res<'w, A>, Res<'w, B>, Res<'w, C>);
        }
    "#;
    let file = syn::parse_file(source).expect("parse lock fixture");
    let found = collect_file_system_params("crates/demo/src/lib.rs", &file);
    assert_eq!(
        found.all,
        BTreeSet::from([
            "crates/demo/src/lib.rs|ExistingParam".to_string(),
            "crates/demo/src/lib.rs|NewCfgAttrParam".to_string(),
            "crates/demo/src/lib.rs|NewQualifiedParam".to_string(),
        ])
    );

    let test_only_file = syn::parse_file(
        r#"
        #![cfg(test)]

        #[derive(SystemParam)]
        struct IgnoredWholeFileParam<'w>(Res<'w, A>, Res<'w, B>, Res<'w, C>);
        "#,
    )
    .expect("parse test-only lock file");
    assert!(
        collect_file_system_params("crates/demo/src/test_only.rs", &test_only_file)
            .all
            .is_empty()
    );

    let baseline = BTreeSet::from([
        "crates/demo/src/lib.rs|ExistingParam".to_string(),
        "crates/demo/src/lib.rs|RetiredParam".to_string(),
    ]);
    let added_and_stale = evaluate_system_param_lock(&found.all, &baseline);
    assert_eq!(added_and_stale.len(), 2);
    assert!(added_and_stale[0].contains(
        "new #[derive(SystemParam)] is disallowed by default; inline parameters into the system, use #[derive(QueryData)] for grouped component access, or split the system by phase"
    ));
    assert!(added_and_stale[0].contains("crates/demo/src/lib.rs|NewQualifiedParam"));
    assert!(added_and_stale[1].contains("stale entries"));
    assert!(added_and_stale[1].contains("crates/demo/src/lib.rs|RetiredParam"));

    let shrunk = BTreeSet::from(["crates/demo/src/lib.rs|ExistingParam".to_string()]);
    assert!(evaluate_system_param_lock(&shrunk, &shrunk).is_empty());
    assert!(evaluate_set_baseline_growth(&shrunk, &baseline, true).is_empty());

    let grown = BTreeSet::from([
        "crates/demo/src/lib.rs|ExistingParam".to_string(),
        "crates/demo/src/lib.rs|NewQualifiedParam".to_string(),
        "crates/demo/src/lib.rs|RetiredParam".to_string(),
    ]);
    assert_eq!(
        evaluate_set_baseline_growth(&grown, &baseline, true).len(),
        1
    );
}

fn evaluate_system_param_lock(
    current: &BTreeSet<String>,
    baseline: &BTreeSet<String>,
) -> Vec<String> {
    let mut errors = Vec::new();
    let added: Vec<String> = current.difference(baseline).cloned().collect();
    if !added.is_empty() {
        errors.push(format!(
            "new #[derive(SystemParam)] is disallowed by default; inline parameters into the system, use #[derive(QueryData)] for grouped component access, or split the system by phase (shrink-only baseline in {SYSTEM_PARAMS_BASELINE_REL_PATH}):\n{}",
            added.join("\n")
        ));
    }
    let stale: Vec<String> = baseline.difference(current).cloned().collect();
    if !stale.is_empty() {
        errors.push(format!(
            "stale entries in {SYSTEM_PARAMS_BASELINE_REL_PATH}; remove retired entries so the shrink-only baseline strictly shrinks:\n{}",
            stale.join("\n")
        ));
    }
    errors
}

fn validate_pipe_struct_entry(line: &str) -> Result<(), String> {
    let Some((path, struct_name)) = line.split_once('|') else {
        return Err(format!(
            "invalid baseline entry `{line}` (expected `<relative_path>|<StructName>`)"
        ));
    };
    if path.is_empty()
        || !path.starts_with("crates/")
        || !path.ends_with(".rs")
        || struct_name.is_empty()
        || struct_name.contains('|')
    {
        return Err(format!(
            "invalid baseline entry `{line}` (expected `<relative_path>|<StructName>`)"
        ));
    }
    Ok(())
}

fn validate_struct_entry(line: &str) -> Result<(), String> {
    let Some((path, struct_name)) = line.split_once("::") else {
        return Err(format!(
            "invalid baseline entry `{line}` (expected `<relative_path>::<StructName>`)"
        ));
    };
    if path.is_empty()
        || !path.ends_with(".rs")
        || struct_name.is_empty()
        || struct_name.contains("::")
    {
        return Err(format!(
            "invalid baseline entry `{line}` (expected `<relative_path>::<StructName>`)"
        ));
    }
    Ok(())
}

fn collect_workspace_system_params() -> &'static SystemParamArityAudit {
    WORKSPACE_SYSTEM_PARAMS.get_or_init(|| {
        workspace_index().with_parsed_files(|workspace| {
            let mut audit = SystemParamArityAudit::default();
            for (meta, file) in workspace.production_files() {
                let file_audit = collect_file_system_params(&meta.rel_path, file);
                audit.all.extend(file_audit.all);
                audit.single_field.extend(file_audit.single_field);
                audit.thin.extend(file_audit.thin);
                audit.oversized.extend(file_audit.oversized);
            }
            audit
        })
    })
}

fn collect_file_system_params(rel: &str, file: &File) -> SystemParamArityAudit {
    let mut audit = SystemParamArityAudit::default();
    if is_test_only_cfg_or_test(&file.attrs) {
        return audit;
    }
    collect_items(rel, &file.items, &mut audit);
    audit
}

fn collect_items(rel: &str, items: &[Item], audit: &mut SystemParamArityAudit) {
    for item in items {
        match item {
            Item::Mod(module) if !is_test_only_cfg_or_test(&module.attrs) => {
                if let Some((_, nested)) = &module.content {
                    collect_items(rel, nested, audit);
                }
            }
            Item::Struct(item_struct)
                if !is_test_only_cfg_or_test(&item_struct.attrs)
                    && has_system_param_derive(&item_struct.attrs) =>
            {
                audit.all.insert(format!("{rel}|{}", item_struct.ident));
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
        .filter(|field| !is_test_only_cfg_or_test(&field.attrs) && !is_phantom_data_type(&field.ty))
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
