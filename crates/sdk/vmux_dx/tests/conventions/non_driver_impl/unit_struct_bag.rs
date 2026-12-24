use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use super::cross_file::resolve_owner_file;
use super::{
    ParsedFileImpls, Workspace, crate_dir_of, is_driver_source, parse_file_impls,
    parsed_crate_fixture, walk_production_sources,
};

const BASELINE_REL_PATH: &str = "crates/sdk/vmux_dx/tests/conventions/unit_struct_impl.baseline";

#[test]
fn non_driver_unit_structs_have_zero_inherent_methods() {
    let root = Workspace::current().0;
    let baseline_path = root.join(BASELINE_REL_PATH);
    assert!(
        !baseline_path.exists(),
        "{} must remain deleted; non-driver unit structs are permanently locked at 0 inherent methods (VMX-993)",
        baseline_path.display()
    );
    let current = collect_workspace_unit_struct_impls(&root);
    let violations: Vec<String> = current
        .iter()
        .map(|((rel, type_name), count)| {
            format!("{rel} (`{type_name}`): unit struct has {count} inherent method(s)")
        })
        .collect();

    assert!(
        violations.is_empty(),
        "stateless unit structs (`struct Foo;`) outside src/driver.rs or src/driver/ are permanently locked at 0 inherent methods (VMX-993); move behavior into private Bevy systems or data-bearing types:\n{}",
        violations.join("\n")
    );
}

#[test]
fn unit_struct_impl_audit_rejects_even_single_method_bags_and_allows_const_only_or_driver() {
    let files = parsed_crate_fixture(&[
        (
            "crates/demo/src/dialog.rs",
            r#"
            struct FolderDialog;
            impl FolderDialog {
                fn pick() -> Option<String> {
                    None
                }
            }

            struct ConstOnly;
            impl ConstOnly {
                const TAG: &'static str = "ok";
            }

            #[cfg(test)]
            mod tests {
                struct TestUnit;
                impl TestUnit {
                    fn helper() {}
                }
            }
            "#,
        ),
        (
            "crates/demo/src/platform/macos.rs",
            r#"
            struct PanicHook;
            impl PanicHook {
                fn install() {}
            }
            "#,
        ),
        (
            "crates/demo/src/driver/legacy.rs",
            r#"
            struct LegacyDriver;
            impl LegacyDriver {
                fn run() {}
            }
            "#,
        ),
    ]);

    let counts = collect_crate_unit_struct_impls("crates/demo", &files);
    assert_eq!(
        counts,
        BTreeMap::from([
            (
                (
                    "crates/demo/src/dialog.rs".to_string(),
                    "FolderDialog".to_string(),
                ),
                1,
            ),
            (
                (
                    "crates/demo/src/platform/macos.rs".to_string(),
                    "PanicHook".to_string(),
                ),
                1,
            ),
        ])
    );
}

fn collect_workspace_unit_struct_impls(root: &Path) -> BTreeMap<(String, String), usize> {
    let mut crates: BTreeMap<String, BTreeMap<String, ParsedFileImpls>> = BTreeMap::new();
    walk_production_sources(&root.join("crates"), root, &mut |rel_path, source| {
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        let crate_dir = crate_dir_of(&rel);
        let parsed = parse_file_impls(&file, is_driver_source(rel_path));
        crates.entry(crate_dir).or_default().insert(rel, parsed);
    });

    let mut counts = BTreeMap::new();
    for (crate_dir, files) in &crates {
        counts.extend(collect_crate_unit_struct_impls(crate_dir, files));
    }
    counts
}

fn collect_crate_unit_struct_impls(
    crate_dir: &str,
    files: &BTreeMap<String, ParsedFileImpls>,
) -> BTreeMap<(String, String), usize> {
    let mut defs_by_type: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut unit_owners: BTreeSet<(String, String)> = BTreeSet::new();
    for (rel, parsed) in files {
        for ty in &parsed.defined_types {
            defs_by_type
                .entry(ty.clone())
                .or_default()
                .insert(rel.clone());
        }
        for unit in &parsed.unit_structs {
            unit_owners.insert((rel.clone(), unit.clone()));
        }
    }

    let mut counts = BTreeMap::new();
    for (rel, parsed) in files {
        if parsed.is_driver {
            continue;
        }
        for (type_name, stat) in &parsed.impls {
            if stat.methods == 0 {
                continue;
            }
            let remote = parsed.explicit_remote.contains(type_name);
            let owner = resolve_owner_file(crate_dir, rel, type_name, remote, &defs_by_type);
            if !unit_owners.contains(&(owner.clone(), type_name.clone())) {
                continue;
            }
            *counts.entry((owner, type_name.clone())).or_insert(0) += stat.methods;
        }
    }
    counts
}
